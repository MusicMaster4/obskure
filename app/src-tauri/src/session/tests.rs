use super::*;
use crate::clipboard::fake::FakeBoard;
use crate::error::Code;
use obskure_core::{
    Clock, CodePolicy, ManualClock, MemoryDevice, PairingKey, RevealField, SettingsPatch, Totp,
};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;

pub(crate) const PASSWORD: &str = "correct horse battery staple velvet";
const START: u64 = 1_800_000_000_000;

#[derive(Default)]
pub(super) struct Recorder(StdMutex<Vec<String>>);

impl Recorder {
    pub(super) fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

impl Sink for Recorder {
    fn state(&self, state: &AppState) {
        self.0
            .lock()
            .unwrap()
            .push(format!("state:{:?}", state.phase).to_lowercase());
    }
    fn items(&self) {
        self.0.lock().unwrap().push("items".into());
    }
    fn opened(&self) {
        self.0.lock().unwrap().push("opened".into());
    }
    fn locked(&self) {
        self.0.lock().unwrap().push("locked".into());
    }
}

pub(crate) struct Rig {
    pub(crate) session: Session,
    pub(super) clock: Arc<ManualClock>,
    idle: Arc<AtomicU64>,
    pub(super) board: Arc<FakeBoard>,
    pub(super) events: Arc<Recorder>,
    pub(super) dir: PathBuf,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn scratch(name: &str) -> PathBuf {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).unwrap();
    let dir = std::env::temp_dir().join(format!(
        "obskure-session-{name}-{}",
        crate::device::hex(&bytes)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn rig_at(dir: PathBuf, clock: Arc<ManualClock>) -> Rig {
    rig_on(dir, clock, Arc::new(MemoryDevice::new("memory:test")))
}

/// A rig on a given computer, so a second session can open the first one's vault.
fn rig_on(dir: PathBuf, clock: Arc<ManualClock>, device: Arc<MemoryDevice>) -> Rig {
    let env = Env::new(device, clock.clone());
    let idle = Arc::new(AtomicU64::new(0));
    let board = Arc::new(FakeBoard::default());
    let events = Arc::new(Recorder::default());
    let idle_read = idle.clone();
    let clipboard = Arc::new(Clipboard::new(
        Box::new(board.clone()),
        clock.clone(),
        Box::new(|_| {}),
    ));
    let session = Session::new(Parts {
        env,
        vault_path: dir.join("vault.obskure"),
        idle: Box::new(move || idle_read.load(Ordering::SeqCst)),
        provider: Box::new(|| Provider::Dpapi),
        sink: events.clone(),
        clipboard,
        version: "1.0.0".into(),
        kdf: Kdf::Test,
    });
    Rig {
        session,
        clock,
        idle,
        board,
        events,
        dir,
    }
}

pub(crate) fn rig(name: &str) -> Rig {
    rig_at(scratch(name), Arc::new(ManualClock::new(START)))
}

/// A vault set up and open. Returns the TOTP secret and the recovery key.
pub(crate) fn onboard(r: &Rig) -> (Totp, String) {
    let view = r.session.setup_begin(PASSWORD).unwrap();
    let totp = Totp::parse(view.secret()).unwrap();
    let key = r
        .session
        .setup_confirm(&totp.code(r.clock.now_ms()))
        .unwrap();
    let groups = key.groups.as_strs();
    let answers = [groups[key.ask[0]], groups[key.ask[1]]];
    r.session.setup_finish(answers).unwrap();
    let recovery = groups.join("-");
    (totp, recovery)
}

/// The next unused authenticator code.
pub(crate) fn next_code(r: &Rig, totp: &Totp) -> String {
    r.clock.advance(30_000);
    totp.code(r.clock.now_ms())
}

pub(super) fn unlock(r: &Rig, totp: &Totp) {
    r.session.unlock(PASSWORD).unwrap();
    r.session.verify_code(&next_code(r, totp)).unwrap();
}

pub(super) fn code(e: ApiError) -> Code {
    e.code()
}

fn login(r: &Rig) -> String {
    let item = serde_json::from_value(serde_json::json!({
        "kind": "login", "title": "Example", "username": "ana", "urls": ["https://example.com"],
        "favorite": false, "password": "hunter2-hunter2"
    }))
    .unwrap();
    r.session.save_item(item).unwrap().id
}

#[test]
fn onboarding_checks_every_step() {
    let r = rig("onboard");
    assert_eq!(r.session.state().phase, Phase::Onboarding);
    assert_eq!(
        code(r.session.setup_confirm("123456").err().unwrap()),
        Code::Expired
    );
    let view = r.session.setup_begin(PASSWORD).unwrap();
    let totp = Totp::parse(view.secret()).unwrap();
    let now = r.clock.now_ms();
    let wrong = if totp.code(now) == "000000" {
        "111111"
    } else {
        "000000"
    };
    assert_eq!(
        code(r.session.setup_confirm(wrong).err().unwrap()),
        Code::WrongCode
    );
    let key = r.session.setup_confirm(&totp.code(now)).unwrap();
    assert_eq!(
        code(r.session.setup_finish(["AAAA", "BBBB"]).unwrap_err()),
        Code::WrongAnswer
    );
    assert_eq!(r.session.state().phase, Phase::Onboarding);
    let groups = key.groups.as_strs();
    r.events.take();
    r.session
        .setup_finish([groups[key.ask[0]], groups[key.ask[1]]])
        .unwrap();
    assert_eq!(r.session.state().phase, Phase::Unlocked);
    assert_eq!(r.events.take(), ["opened", "items", "state:unlocked"]);
    assert!(r.dir.join("vault.obskure").is_file());
    assert_eq!(
        code(r.session.setup_begin(PASSWORD).err().unwrap()),
        Code::Invalid
    );
}

#[test]
fn weak_passwords_are_refused() {
    let r = rig("weak");
    assert_eq!(
        code(r.session.setup_begin("password").err().unwrap()),
        Code::WeakPassword
    );
}

#[test]
fn lock_and_unlock_take_password_then_code() {
    let r = rig("unlock");
    let (totp, _) = onboard(&r);
    let id = login(&r);
    r.session
        .copy(&id, obskure_core::CopyField::Password)
        .unwrap();
    assert_eq!(r.board.text(), Some(("hunter2-hunter2".into(), true)));
    r.events.take();

    r.session.lock();
    assert_eq!(r.events.take(), ["locked", "state:locked"]);
    assert_eq!(r.board.text(), None, "lock clears the clipboard");
    assert_eq!(code(r.session.list_items().unwrap_err()), Code::Locked);
    assert_eq!(
        code(r.session.verify_code("123456").unwrap_err()),
        Code::Expired
    );

    assert_eq!(
        code(r.session.unlock("wrong password").unwrap_err()),
        Code::WrongPassword
    );
    r.session.unlock(PASSWORD).unwrap();
    assert_eq!(r.session.state().phase, Phase::Code);
    assert_eq!(
        code(r.session.list_items().unwrap_err()),
        Code::Locked,
        "no items before the code"
    );
    assert_eq!(code(r.session.unlock(PASSWORD).unwrap_err()), Code::Invalid);
    r.session.verify_code(&next_code(&r, &totp)).unwrap();
    assert_eq!(r.session.list_items().unwrap().len(), 1);
    let pw = r.session.reveal(&id, RevealField::Password).unwrap();
    assert_eq!(pw.as_str(), "hunter2-hunter2");
}

#[test]
fn five_wrong_codes_go_back_to_the_password() {
    let r = rig("codes");
    let (totp, _) = onboard(&r);
    r.session.lock();
    r.session.unlock(PASSWORD).unwrap();
    let right = totp.code(r.clock.now_ms());
    let wrong = if right == "000000" {
        "111111"
    } else {
        "000000"
    };
    for left in (1..5).rev() {
        let e = r.session.verify_code(wrong).unwrap_err();
        assert_eq!(code(e), Code::WrongCode);
        assert_eq!(serde_json::to_value(e).unwrap()["left"], left);
        assert_eq!(r.session.state().phase, Phase::Code);
    }
    assert_eq!(
        code(r.session.verify_code(wrong).unwrap_err()),
        Code::WrongCode
    );
    assert_eq!(r.session.state().phase, Phase::Locked);
    unlock(&r, &totp);
    assert_eq!(r.session.state().phase, Phase::Unlocked);
}

#[test]
fn the_code_step_expires() {
    let r = rig("expire");
    let (_totp, _) = onboard(&r);
    r.session.lock();
    r.session.unlock(PASSWORD).unwrap();
    r.clock.advance(2 * 60_000);
    r.session.tick();
    assert_eq!(r.session.state().phase, Phase::Code);
    r.clock.advance(1);
    r.events.take();
    r.session.tick();
    assert_eq!(r.session.state().phase, Phase::Locked);
    assert!(r.events.take().contains(&"locked".to_string()));
}

#[test]
fn idle_time_locks_the_vault() {
    let r = rig("idle");
    onboard(&r);
    let state = r.session.state();
    assert_eq!(state.lock_seconds, 600);
    assert_eq!(state.lock_at, Some(r.clock.now_ms() + 600_000));
    r.idle.store(599_999, Ordering::SeqCst);
    r.session.tick();
    assert_eq!(r.session.state().phase, Phase::Unlocked);
    assert_eq!(r.session.state().lock_at, Some(r.clock.now_ms() + 1));

    let patch = SettingsPatch {
        auto_lock_minutes: Some(1),
        ..Default::default()
    };
    r.session.set_vault_settings(&patch).unwrap();
    r.idle.store(60_000, Ordering::SeqCst);
    r.session.tick();
    let state = r.session.state();
    assert_eq!(state.phase, Phase::Locked);
    assert_eq!(
        state.lock_seconds, 60,
        "the vault's setting is kept while locked"
    );
    assert_eq!(state.lock_at, None);
}

#[test]
fn wrong_passwords_are_throttled() {
    let r = rig("throttle");
    onboard(&r);
    r.session.lock();
    for _ in 0..5 {
        assert_eq!(
            code(r.session.unlock("nope nope").unwrap_err()),
            Code::WrongPassword
        );
    }
    let e = r.session.unlock("nope nope").unwrap_err();
    assert!(matches!(code(e), Code::WrongPassword | Code::Throttled));
    let retry_at = r.session.state().retry_at.expect("a wait has started");
    assert!(retry_at > r.clock.now_ms());
    let e = r.session.unlock(PASSWORD).unwrap_err();
    assert_eq!(code(e), Code::Throttled);
    assert_eq!(serde_json::to_value(e).unwrap()["retryAt"], retry_at);
    r.clock.set(retry_at);
    r.session.unlock(PASSWORD).unwrap();
}

#[test]
fn secrets_need_a_code_per_the_setting() {
    let r = rig("gate");
    let (totp, _) = onboard(&r);
    let id = login(&r);
    // five_minutes (default): fine right after unlocking, a code after five minutes.
    r.session.reveal(&id, RevealField::Password).unwrap();
    r.clock.advance(5 * 60_000 + 1);
    assert_eq!(
        code(r.session.reveal(&id, RevealField::Password).unwrap_err()),
        Code::CodeRequired
    );
    assert_eq!(
        code(
            r.session
                .copy(&id, obskure_core::CopyField::Password)
                .unwrap_err()
        ),
        Code::CodeRequired
    );
    assert_eq!(r.board.text(), None);
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    r.session.reveal(&id, RevealField::Password).unwrap();

    let always = SettingsPatch {
        code_for_secrets: Some(CodePolicy::Always),
        ..Default::default()
    };
    r.session.set_vault_settings(&always).unwrap();
    assert_eq!(
        code(r.session.reveal(&id, RevealField::Password).unwrap_err()),
        Code::CodeRequired
    );
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    r.session.reveal(&id, RevealField::Password).unwrap();
    assert_eq!(
        code(r.session.reveal(&id, RevealField::Password).unwrap_err()),
        Code::CodeRequired,
        "one reveal per code"
    );

    let unlock_only = SettingsPatch {
        code_for_secrets: Some(CodePolicy::UnlockOnly),
        ..Default::default()
    };
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    r.session.set_vault_settings(&unlock_only).unwrap();
    r.clock.advance(60 * 60_000);
    r.session.reveal(&id, RevealField::Password).unwrap();
}

#[test]
fn loosening_the_code_setting_takes_a_code() {
    let r = rig("loosen");
    let (totp, _) = onboard(&r);
    let policy = |p| SettingsPatch {
        code_for_secrets: Some(p),
        ..Default::default()
    };
    let refused = |p| {
        r.session
            .set_vault_settings(&policy(p))
            .err()
            .map(|e| e.code())
    };
    // Right after unlocking, by someone at the open vault or a script in the page.
    assert_eq!(refused(CodePolicy::UnlockOnly), Some(Code::CodeRequired));
    // Tightening never asks.
    r.session
        .set_vault_settings(&policy(CodePolicy::Always))
        .unwrap();
    assert_eq!(refused(CodePolicy::FiveMinutes), Some(Code::CodeRequired));
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    r.session
        .set_vault_settings(&policy(CodePolicy::FiveMinutes))
        .unwrap();
    assert_eq!(
        refused(CodePolicy::UnlockOnly),
        Some(Code::CodeRequired),
        "a code is spent by one change"
    );
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    r.clock.advance(60_001);
    assert_eq!(
        refused(CodePolicy::UnlockOnly),
        Some(Code::CodeRequired),
        "a code confirmed over a minute ago"
    );
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    r.session.lock();
    unlock(&r, &totp);
    assert_eq!(
        refused(CodePolicy::UnlockOnly),
        Some(Code::CodeRequired),
        "locking forgets a confirmed code"
    );
    assert_eq!(
        r.session.vault_settings().unwrap().code_for_secrets,
        CodePolicy::FiveMinutes
    );
    // Other settings never ask.
    let other = SettingsPatch {
        clipboard_seconds: Some(60),
        ..Default::default()
    };
    r.session.set_vault_settings(&other).unwrap();
}

#[test]
fn turning_autofill_on_tells_the_extension() {
    let r = rig("autofill");
    onboard(&r);
    r.events.take();
    let other = SettingsPatch {
        clipboard_seconds: Some(60),
        ..Default::default()
    };
    r.session.set_vault_settings(&other).unwrap();
    assert!(!r.events.take().contains(&"items".to_string()));
    let autofill = SettingsPatch {
        autofill: Some(true),
        ..Default::default()
    };
    r.session.set_vault_settings(&autofill).unwrap();
    assert!(r.events.take().contains(&"items".to_string()));
}

#[test]
fn copy_text_only_while_onboarding_or_open() {
    let r = rig("copytext");
    r.session.copy_text("ABCD-EFGH").unwrap();
    assert_eq!(r.board.text(), Some(("ABCD-EFGH".into(), true)));
    assert_eq!(code(r.session.copy_text("").unwrap_err()), Code::Invalid);
    assert_eq!(
        code(r.session.copy_text(&"x".repeat(4097)).unwrap_err()),
        Code::Invalid
    );
    onboard(&r);
    r.session.lock();
    assert_eq!(code(r.session.copy_text("x").unwrap_err()), Code::Locked);
}

#[test]
fn a_copy_stays_after_locking_when_clearing_is_off() {
    let r = rig("clipoff");
    let (totp, _) = onboard(&r);
    r.session.copy_text("cleared").unwrap();
    r.session.lock();
    assert_eq!(r.board.text(), None);

    unlock(&r, &totp);
    r.session.copy_text("pending").unwrap();
    let off = SettingsPatch {
        clipboard_seconds: Some(0),
        ..Default::default()
    };
    r.session.set_vault_settings(&off).unwrap();
    r.session.lock();
    assert_eq!(r.board.text(), Some(("pending".into(), true)));

    unlock(&r, &totp);
    r.session.copy_text("kept").unwrap();
    r.session.lock();
    assert_eq!(r.board.text(), Some(("kept".into(), true)));
}

#[test]
fn lock_during_slow_work_applies_when_it_returns() {
    let r = rig("busy");
    let (totp, _) = onboard(&r);
    r.session.lock();
    r.session.unlock(PASSWORD).unwrap();
    // Check the stage out by hand, as slow work would.
    let lease = r.session.lease(|_| true, ApiError::INVALID).unwrap();
    assert_eq!(
        r.session.state().phase,
        Phase::Code,
        "state() does not wait"
    );
    std::thread::scope(|s| {
        s.spawn(|| r.session.lock());
    });
    assert_eq!(
        r.session.state().phase,
        Phase::Locked,
        "reported locked at once"
    );
    let locked = LockedVault::open(&r.session.env, &r.session.vault_path).unwrap();
    let vault = match locked
        .unlock(PASSWORD)
        .unwrap()
        .verify_code(&next_code(&r, &totp))
    {
        Ok(v) => v,
        Err(_) => panic!("code"),
    };
    lease.finish(Stage::Unlocked(Box::new(vault)));
    assert_eq!(
        r.session.state().phase,
        Phase::Locked,
        "the returned vault was locked"
    );
    assert_eq!(code(r.session.list_items().unwrap_err()), Code::Locked);
}

#[test]
fn a_damaged_file_says_corrupt() {
    let dir = scratch("broken");
    std::fs::write(dir.join("vault.obskure"), b"not a vault at all").unwrap();
    let r = rig_at(dir, Arc::new(ManualClock::new(START)));
    assert_eq!(r.session.state().phase, Phase::Locked);
    assert_eq!(code(r.session.unlock(PASSWORD).unwrap_err()), Code::Corrupt);
    assert_eq!(
        code(r.session.setup_begin(PASSWORD).err().unwrap()),
        Code::Invalid
    );
}

#[test]
fn a_file_held_at_startup_opens_once_free() {
    use std::os::windows::fs::OpenOptionsExt;
    let device = Arc::new(MemoryDevice::new("memory:held"));
    let clock = Arc::new(ManualClock::new(START));
    let first = rig_on(scratch("held"), clock.clone(), device.clone());
    let (totp, _) = onboard(&first);
    first.session.lock();
    // A scanner or a sync tool holds the file, without sharing it, as the app starts.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(first.dir.join("vault.obskure"))
        .unwrap();
    let r = rig_on(first.dir.clone(), clock, device);
    assert_eq!(r.session.state().phase, Phase::Locked);
    assert_eq!(code(r.session.unlock(PASSWORD).unwrap_err()), Code::Io);
    drop(held);
    r.session.unlock(PASSWORD).unwrap();
    r.session.verify_code(&next_code(&r, &totp)).unwrap();
    assert!(r.session.is_unlocked());
}

#[test]
fn a_damaged_file_that_vanishes_is_not_offered_for_a_new_vault() {
    let dir = scratch("vanish");
    std::fs::write(dir.join("vault.obskure"), b"not a vault at all").unwrap();
    let r = rig_at(dir.clone(), Arc::new(ManualClock::new(START)));
    std::fs::remove_file(dir.join("vault.obskure")).unwrap();
    assert_eq!(code(r.session.unlock(PASSWORD).unwrap_err()), Code::Corrupt);
    assert_eq!(
        code(r.session.setup_begin(PASSWORD).err().unwrap()),
        Code::Invalid
    );
}

#[test]
fn recovery_sets_up_a_new_authenticator() {
    let r = rig("recover");
    let (_old, recovery) = onboard(&r);
    login(&r);
    r.session.lock();
    let e = r
        .session
        .recover_begin(None, PASSWORD, "0000-0000-0000-0000-0000-0000-0000-0000");
    assert_eq!(code(e.err().unwrap()), Code::WrongRecoveryKey);
    let view = r.session.recover_begin(None, PASSWORD, &recovery).unwrap();
    let fresh = Totp::parse(view.secret()).unwrap();
    r.session
        .recover_confirm(&fresh.code(r.clock.now_ms()))
        .unwrap();
    assert_eq!(r.session.state().phase, Phase::Unlocked);
    assert_eq!(r.session.list_items().unwrap().len(), 1);
    r.session.lock();
    unlock(&r, &fresh);
}

#[test]
fn a_picked_vault_is_restored_during_onboarding_only() {
    let first = rig("picked");
    let (_totp, recovery) = onboard(&first);
    login(&first);
    first.session.lock();
    let picked = first.dir.join("vault.obskure");

    let r = rig_at(scratch("restore"), first.clock.clone());
    let view = r
        .session
        .recover_begin(Some(picked.clone()), PASSWORD, &recovery)
        .unwrap();
    let fresh = Totp::parse(view.secret()).unwrap();
    r.session
        .recover_confirm(&fresh.code(r.clock.now_ms()))
        .unwrap();
    assert_eq!(r.session.list_items().unwrap().len(), 1);
    assert!(r.dir.join("vault.obskure").is_file());
    let e = r.session.recover_begin(Some(picked), PASSWORD, &recovery);
    assert_eq!(code(e.err().unwrap()), Code::Invalid);
}

#[test]
fn locking_forgets_flows_in_progress() {
    let r = rig("forget");
    let view = r.session.setup_begin(PASSWORD).unwrap();
    let totp = Totp::parse(view.secret()).unwrap();
    r.session.lock();
    assert_eq!(r.session.state().phase, Phase::Onboarding);
    assert_eq!(
        code(
            r.session
                .setup_confirm(&totp.code(r.clock.now_ms()))
                .err()
                .unwrap()
        ),
        Code::Expired
    );
    r.session.setup_begin(PASSWORD).unwrap();
    r.session.setup_cancel();
    assert_eq!(
        code(r.session.setup_confirm("123456").err().unwrap()),
        Code::Expired
    );
}

#[test]
fn pairings_keep_the_bridge_id() {
    let r = rig("pair");
    onboard(&r);
    let key = PairingKey::from_slice(&[9u8; 32]).unwrap();
    let id = "0123456789abcdef0123456789abcdef";
    r.session.add_pairing(id, "Chrome", &key).unwrap();
    assert_eq!(r.session.pairings()[0].id, id);
    assert!(r.session.pairing_key(id).is_some());
    r.session.lock();
    assert!(r.session.pairings().is_empty());
    assert!(r.session.pairing_key(id).is_none());
}

#[test]
fn trusted_pc_resumes_only_when_active_and_never_refreshes_the_deadline() {
    let device = Arc::new(MemoryDevice::new("remembered"));
    let r = rig_on(
        scratch("remember"),
        Arc::new(ManualClock::new(START)),
        device.clone(),
    );
    let (totp, _) = onboard(&r);
    let id = login(&r);
    r.session.lock();
    r.session.unlock(PASSWORD).unwrap();
    r.session.sign_in(&next_code(&r, &totp), true).unwrap();
    let end = r.clock.now_ms() + trust::TERM;
    assert_eq!(r.session.state().lock_at, Some(end));
    r.idle.store(60 * 60 * 1000, Ordering::SeqCst);
    r.session.tick();
    assert!(r.session.is_unlocked());
    r.session.pause();
    r.session.resume_when_active(|| false);
    assert!(!r.session.is_unlocked());
    r.session.resume_when_active(|| true);
    assert!(r.session.is_unlocked());
    assert_eq!(
        code(r.session.reveal(&id, RevealField::Password).unwrap_err()),
        Code::CodeRequired
    );
    r.session.pause();
    r.clock.advance(trust::TERM - 1);
    let restart = rig_on(r.dir.clone(), r.clock.clone(), device);
    restart.session.resume_when_active(|| true);
    assert_eq!(restart.session.state().lock_at, Some(end));
    r.clock.advance(1);
    restart.session.tick();
    restart.session.resume_when_active(|| true);
    assert!(!restart.session.is_unlocked());
}

#[test]
fn manual_lock_revokes_local_trust() {
    let r = rig("manual-lock");
    let (totp, _) = onboard(&r);
    r.session.lock();
    r.session.unlock(PASSWORD).unwrap();
    r.session.sign_in(&next_code(&r, &totp), true).unwrap();
    assert!(r.session.state().trusted_until.is_some());
    r.session.lock_now();
    assert!(!r.dir.join("vault.ticket").exists());
    r.session.resume_when_active(|| true);
    assert!(!r.session.is_unlocked());
}
