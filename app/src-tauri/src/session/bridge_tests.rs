//! The extension's side of the session, without a browser: the guard, automatic saves,
//! recent passwords, the new settings and a disk that refuses to save.

use super::tests::{code, next_code, onboard, rig, unlock, Rig, PASSWORD};
use super::*;
use crate::error::Code;
use obskure_core::{ItemInput, SettingsPatch};

/// `unwrap_err` for values that keep secrets out of `Debug`.
trait Failed {
    fn failed(self) -> ApiError;
}

impl<T> Failed for ApiResult<T> {
    fn failed(self) -> ApiError {
        match self {
            Ok(_) => panic!("expected an error"),
            Err(e) => e,
        }
    }
}

/// A login with a code for `https://site{n}.com`. Returns its id and a page to fill.
fn site(r: &Rig, n: usize) -> (String, String) {
    let item: ItemInput = serde_json::from_value(serde_json::json!({
        "kind": "login", "title": format!("Site {n}"), "username": "ana",
        "urls": [format!("https://site{n}.com")], "favorite": false,
        "password": format!("Pa55-word-{n}"), "otp": "JBSWY3DPEHPK3PXP"
    }))
    .unwrap();
    let id = r.session.save_item(item).unwrap().id;
    (id, format!("https://site{n}.com/login"))
}

fn hand_out(r: &Rig, n: usize, (id, url): &(String, String)) -> ApiResult<()> {
    if n.is_multiple_of(2) {
        r.session.fill(id, url).map(drop)
    } else {
        r.session.otp_for(id, url).map(drop)
    }
}

#[test]
fn a_browser_asking_for_too_many_logins_locks_the_app() {
    let r = rig("guard");
    let (totp, _) = onboard(&r);
    let sites: Vec<_> = (0..12).map(|n| site(&r, n)).collect();
    for (n, s) in sites[..10].iter().enumerate() {
        hand_out(&r, n, s).unwrap();
    }
    // The same logins again cost nothing; a refused page costs nothing either.
    for (n, s) in sites[..10].iter().enumerate() {
        hand_out(&r, n + 1, s).unwrap();
    }
    let elsewhere = r.session.fill(&sites[10].0, "https://other.com/");
    assert_eq!(code(elsewhere.failed()), Code::Invalid);
    assert!(r.session.is_unlocked());
    r.events.take();

    assert_eq!(
        code(r.session.fill(&sites[10].0, &sites[10].1).failed()),
        Code::Locked
    );
    let state = r.session.state();
    assert_eq!((state.phase, state.locked_by_guard), (Phase::Locked, true));
    let events = r.events.take();
    assert!(events.contains(&"locked".to_string()), "{events:?}");

    // Unlocking clears the flag and starts the count again.
    unlock(&r, &totp);
    assert!(!r.session.state().locked_by_guard);
    for (n, s) in sites[1..11].iter().enumerate() {
        hand_out(&r, n, s).unwrap();
    }
    // Five minutes later the oldest have left the count.
    r.clock.advance(5 * 60_000);
    hand_out(&r, 0, &sites[11]).unwrap();
    assert!(r.session.is_unlocked());
}

#[test]
fn a_disk_that_refuses_saves_shows_in_the_state() {
    let r = rig("disk");
    let (totp, _) = onboard(&r);
    site(&r, 0);
    let backups = r.dir.join("backups");
    std::fs::remove_dir_all(&backups).unwrap();
    std::fs::write(&backups, b"in the way").unwrap();
    r.events.take();

    assert!(r.session.save_item(site_input(1)).is_err());
    assert!(r.session.state().save_failed);
    assert_eq!(r.events.take(), ["state:unlocked"]);

    // It opens all the same, and says so.
    r.session.lock();
    unlock(&r, &totp);
    assert!(r.session.state().save_failed);
    assert_eq!(r.session.list_items().unwrap().len(), 1);

    std::fs::remove_file(&backups).unwrap();
    r.events.take();
    r.session.save_item(site_input(1)).unwrap();
    assert!(!r.session.state().save_failed);
    assert!(r.events.take().contains(&"state:unlocked".to_string()));
}

fn site_input(n: usize) -> ItemInput {
    serde_json::from_value(serde_json::json!({
        "kind": "login", "title": format!("Site {n}"), "username": "ana",
        "urls": [format!("https://site{n}.com")], "favorite": false, "password": "pw"
    }))
    .unwrap()
}

#[test]
fn automatic_saves_reach_the_window_and_can_be_taken_back() {
    let r = rig("autosave");
    onboard(&r);
    let url = "https://shop.com/login";
    assert!(r.session.check_login(url, "ana", "Shop-Pa55").unwrap().auto);
    r.events.take();
    let saved = r
        .session
        .save_login(url, "", "ana", "Shop-Pa55", None, true)
        .unwrap();
    assert_eq!(r.events.take(), ["items"]);
    let undo = saved.undo.unwrap();
    r.session.undo(&undo).unwrap();
    assert_eq!(r.events.take(), ["items"]);
    assert!(r.session.list_items().unwrap().is_empty());
    assert_eq!(code(r.session.undo(&undo).failed()), Code::Invalid);

    // Not secure: the extension has to ask.
    let busy = r
        .session
        .save_login("http://shop.com/", "", "ana", "Shop-Pa55", None, true)
        .failed();
    assert_eq!(busy.bridge(), obskure_bridge::ops::ErrorCode::Busy);

    r.session.lock();
    assert_eq!(
        code(r.session.check_login(url, "ana", "x").failed()),
        Code::Locked
    );
    assert_eq!(code(r.session.emails(url).failed()), Code::Locked);
    assert_eq!(
        code(r.session.generate_for_page(Some(url), None, None).failed()),
        Code::Locked
    );
}

#[test]
fn recent_passwords_are_kept_and_follow_the_code_setting() {
    let r = rig("generated");
    let (totp, recovery) = onboard(&r);
    r.session.copy_text("Copied-Pa55").unwrap();
    // The vault's own recovery key, copied from Settings, is not kept.
    r.session.copy_text(&recovery).unwrap();
    let made = r
        .session
        .generate_for_page(Some("https://www.shop.com/join"), Some(20), Some(true))
        .unwrap();
    r.session.generate_for_page(None, None, None).unwrap();
    let list = r.session.list_generated().unwrap();
    assert_eq!(
        list.iter().map(|g| g.host.as_str()).collect::<Vec<_>>(),
        ["shop.com", ""]
    );
    assert_eq!(
        r.session.reveal_generated(&list[0].id).unwrap().as_str(),
        made.value()
    );

    // Five minutes after the last code, the default asks again.
    r.clock.advance(5 * 60_000 + 1);
    let older = &list[1].id;
    assert_eq!(
        code(r.session.reveal_generated(older).failed()),
        Code::CodeRequired
    );
    assert_eq!(
        code(r.session.copy_generated(older).failed()),
        Code::CodeRequired
    );
    r.session.confirm_code(&next_code(&r, &totp)).unwrap();
    assert_eq!(r.session.copy_generated(older).unwrap(), 30);
    assert_eq!(r.board.text(), Some(("Copied-Pa55".into(), true)));
    assert_eq!(
        code(r.session.copy_generated("nope").failed()),
        Code::NotFound
    );

    r.session.clear_generated().unwrap();
    assert!(r.session.list_generated().unwrap().is_empty());
    r.session.lock();
    assert_eq!(code(r.session.list_generated().failed()), Code::Locked);
    assert_eq!(code(r.session.clear_generated().failed()), Code::Locked);
}

#[test]
fn auto_save_and_default_email_live_in_the_vault() {
    let r = rig("settings");
    onboard(&r);
    let s = r.session.vault_settings().unwrap();
    assert!(s.auto_save && s.autofill && s.default_email.is_empty());
    let next = r
        .session
        .set_vault_settings(&SettingsPatch {
            auto_save: Some(false),
            default_email: Some("ana@example.com".into()),
            ..Default::default()
        })
        .unwrap();
    assert!(!next.auto_save);
    let bad = SettingsPatch {
        default_email: Some("ana at example".into()),
        ..Default::default()
    };
    assert_eq!(
        code(r.session.set_vault_settings(&bad).failed()),
        Code::Invalid
    );
    let url = "https://shop.com/signup";
    let found = r.session.emails(url).unwrap();
    assert_eq!(found.default.as_deref(), Some("ana@example.com"));
    assert!(!r.session.check_login(url, "ana", "Pa55").unwrap().auto);
}

#[test]
fn resetting_the_authenticator_takes_a_code() {
    let r = rig("resetauth");
    let (totp, _) = onboard(&r);
    let wrong = r.session.reset_authenticator_begin(PASSWORD, "000000");
    assert_eq!(code(wrong.failed()), Code::WrongCode);
    let fresh = next_code(&r, &totp);
    let wrong = r
        .session
        .reset_authenticator_begin("not the password", &fresh);
    assert_eq!(code(wrong.failed()), Code::WrongPassword);
    assert!(r
        .session
        .reset_authenticator_begin(PASSWORD, &fresh)
        .is_ok());
}

#[test]
fn a_wrong_code_reports_the_state() {
    let r = rig("codestate");
    onboard(&r);
    r.session.lock();
    r.session.unlock(PASSWORD).unwrap();
    r.events.take();
    assert_eq!(
        code(r.session.verify_code("000000").failed()),
        Code::WrongCode
    );
    assert_eq!(r.events.take(), ["state:code"]);
    assert_eq!(
        code(r.session.confirm_code("000000").failed()),
        Code::Locked
    );
}
