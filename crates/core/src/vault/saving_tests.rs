//! Logins typed on a page, automatic saves and taking them back, the addresses offered
//! for sign-ups, and the recent passwords. Every rule the extension follows is here.

use super::tests::{login, Fixture};
use super::*;
use crate::clock::{Clock, DAY, MINUTE};
use crate::items::{ItemInput, ItemKind, Patch};
use crate::settings::{CodePolicy, SettingsPatch};

const GITHUB: &str = "https://github.com/login";

fn patch(vault: &mut Vault, patch: SettingsPatch) {
    vault.set_settings(&patch).unwrap();
}

/// So reveals in these tests never wait for a code.
fn open_vault() -> (Fixture, Vault) {
    let (f, mut vault) = Fixture::new();
    patch(
        &mut vault,
        SettingsPatch {
            code_for_secrets: Some(CodePolicy::UnlockOnly),
            ..Default::default()
        },
    );
    (f, vault)
}

fn password(vault: &mut Vault, id: &str) -> String {
    vault
        .reveal(id, RevealField::Password)
        .unwrap()
        .as_str()
        .to_owned()
}

fn auto_mark(vault: &Vault, id: &str) -> Option<u64> {
    vault.entry(id).unwrap().auto_saved_at
}

fn check(vault: &Vault, url: &str, username: &str, password: &str) -> (CheckAction, bool) {
    let found = vault.check_login(url, username, password).unwrap();
    (found.action, found.auto)
}

#[test]
fn automatic_saves_follow_the_rules() {
    let (f, mut vault) = open_vault();
    let user = "ana@example.com";
    assert_eq!(
        check(&vault, GITHUB, user, "Fresh-Pa55"),
        (CheckAction::Save, true)
    );
    let saved = vault
        .save_login(GITHUB, "", user, "Fresh-Pa55", None, true)
        .unwrap();
    assert_eq!(saved.undo.as_ref().map(Undo::id), Some(saved.id.as_str()));
    let item = vault.item(&saved.id).unwrap();
    assert_eq!(item.title, "github.com");
    assert_eq!(item.urls, vec!["https://github.com".to_string()]);
    assert_eq!(auto_mark(&vault, &saved.id), Some(f.clock.now_ms()));
    assert_eq!(
        check(&vault, GITHUB, user, "Fresh-Pa55"),
        (CheckAction::None, false)
    );

    // A plain http page asks first, and saves once the user says so.
    let http = "http://shop.example.com/login";
    assert_eq!(
        check(&vault, http, "me", "Shop-Pa55"),
        (CheckAction::Save, false)
    );
    assert_eq!(
        vault
            .save_login(http, "", "me", "Shop-Pa55", None, true)
            .err(),
        Some(Error::Busy)
    );
    let asked = vault
        .save_login(http, "", "me", "Shop-Pa55", None, false)
        .unwrap();
    assert!(asked.undo.is_none());
    assert_eq!(auto_mark(&vault, &asked.id), None);
    // A page served by this computer is as private as https.
    assert!(check(&vault, "http://localhost:8080/", "dev", "Dev-Pa55").1);

    // Switched off, every save asks.
    patch(
        &mut vault,
        SettingsPatch {
            auto_save: Some(false),
            ..Default::default()
        },
    );
    let news = "https://news.example.org/";
    assert_eq!(
        check(&vault, news, "me", "News-Pa55"),
        (CheckAction::Save, false)
    );
    assert_eq!(
        vault
            .save_login(news, "", "me", "News-Pa55", None, true)
            .err(),
        Some(Error::Busy)
    );
    assert_eq!(vault.items().len(), 2);
}

#[test]
fn ten_automatic_saves_then_the_extension_asks() {
    let (f, mut vault) = open_vault();
    let url = |n: u32| format!("https://site{n}.com/");
    for n in 0..10 {
        let saved = vault
            .save_login(&url(n), "", "me", "Pa55-word", None, true)
            .unwrap();
        if n == 0 {
            vault.undo(saved.undo.as_ref().unwrap()).unwrap();
        }
    }
    // A save taken back still counts.
    assert_eq!(
        check(&vault, &url(10), "me", "Pa55-word"),
        (CheckAction::Save, false)
    );
    assert_eq!(
        vault
            .save_login(&url(10), "", "me", "Pa55-word", None, true)
            .err(),
        Some(Error::Busy)
    );
    // Asking still works.
    vault
        .save_login(&url(10), "", "me", "Pa55-word", None, false)
        .unwrap();
    f.clock.advance(10 * MINUTE);
    assert!(check(&vault, &url(11), "me", "Pa55-word").1);
}

#[test]
fn a_password_generated_for_the_page_updates_without_asking() {
    let (_f, mut vault) = open_vault();
    let item = vault
        .save_item(login("GitHub", "https://github.com", "ana", "Old-Pa55"))
        .unwrap();
    // Typed by hand: the user is asked.
    let found = vault.check_login(GITHUB, "ana", "Typed-Pa55").unwrap();
    assert_eq!(
        (found.action, found.id.as_deref(), found.auto),
        (CheckAction::Update, Some(item.id.as_str()), false)
    );
    assert_eq!(
        vault
            .save_login(GITHUB, "", "ana", "Typed-Pa55", Some(&item.id), true)
            .err(),
        Some(Error::Busy)
    );
    // Generated for this host, `www.` or not: no question.
    vault
        .remember_generated(Some("https://www.github.com/settings"), "Gen-Pa55-1")
        .unwrap();
    assert_eq!(
        check(&vault, GITHUB, "ana", "Gen-Pa55-1"),
        (CheckAction::Update, true)
    );
    // Only for exactly that item.
    assert_eq!(
        vault
            .save_login(GITHUB, "", "ana", "Gen-Pa55-1", None, true)
            .err(),
        Some(Error::Busy)
    );
    let saved = vault
        .save_login(GITHUB, "", "ana", "Gen-Pa55-1", Some(&item.id), true)
        .unwrap();
    assert!(saved.undo.is_some());
    assert_eq!(password(&mut vault, &item.id), "Gen-Pa55-1");
    assert_eq!(
        vault.reveal_history(&item.id).unwrap()[0].password(),
        "Old-Pa55"
    );
}

#[test]
fn an_item_on_another_host_is_never_updated_without_asking() {
    let (_f, mut vault) = open_vault();
    let item = vault
        .save_item(login("GitHub", "https://github.com", "ana", "Old-Pa55"))
        .unwrap();
    let gist = "https://gist.github.com/";
    vault.remember_generated(Some(gist), "Gen-Pa55-2").unwrap();
    let found = vault.check_login(gist, "ana", "Gen-Pa55-2").unwrap();
    assert_eq!(
        (found.action, found.id.as_deref(), found.auto),
        (CheckAction::Update, Some(item.id.as_str()), false)
    );
    assert_eq!(
        vault
            .save_login(gist, "", "ana", "Gen-Pa55-2", Some(&item.id), true)
            .err(),
        Some(Error::Busy)
    );
    // Asked and confirmed, the same site may.
    vault
        .save_login(gist, "", "ana", "Gen-Pa55-2", Some(&item.id), false)
        .unwrap();
    // Another site never touches it, asked or not.
    let evil = "https://github.com.evil.example/";
    for (auto, refused) in [(false, Error::Mismatch), (true, Error::Busy)] {
        assert_eq!(
            vault
                .save_login(evil, "", "ana", "Stolen-1", Some(&item.id), auto)
                .err(),
            Some(refused)
        );
    }
    assert_eq!(password(&mut vault, &item.id), "Gen-Pa55-2");
}

#[test]
fn a_corrected_password_follows_an_automatic_save_for_ten_minutes() {
    let (f, mut vault) = open_vault();
    let saved = vault
        .save_login(GITHUB, "", "ana", "Typo-Pa55", None, true)
        .unwrap();
    f.clock.advance(5 * MINUTE);
    assert_eq!(
        check(&vault, GITHUB, "ana", "Right-Pa55"),
        (CheckAction::Update, true)
    );
    vault
        .save_login(GITHUB, "", "ana", "Right-Pa55", Some(&saved.id), true)
        .unwrap();
    f.clock.advance(10 * MINUTE + 1);
    assert_eq!(
        check(&vault, GITHUB, "ana", "Later-Pa55"),
        (CheckAction::Update, false)
    );
    // An edit by the owner ends it at once.
    let other = vault
        .save_login("https://gitlab.com/", "", "ana", "Lab-Pa55", None, true)
        .unwrap();
    let mut edit = login("GitLab", "https://gitlab.com", "ana", "Lab-Pa55");
    edit.id = Some(other.id.clone());
    vault.save_item(edit).unwrap();
    assert_eq!(auto_mark(&vault, &other.id), None);
    assert_eq!(
        check(&vault, "https://gitlab.com/", "ana", "Lab-Pa55-2"),
        (CheckAction::Update, false)
    );
}

#[test]
fn hostile_call_orders_are_refused() {
    let (_f, mut vault) = open_vault();
    let a = vault
        .save_login(GITHUB, "", "ana", "A-Pa55", None, true)
        .unwrap();
    let b = vault
        .save_item(login("Lab", "https://gitlab.com", "ana", "B-Pa55"))
        .unwrap();
    let busy = Some(Error::Busy);
    // No check needed first: the rules run inside the save.
    let tries: [(&str, &str, &str, Option<&str>); 5] = [
        // Same password: nothing to save.
        (GITHUB, "ana", "A-Pa55", Some(&a.id)),
        (GITHUB, "ana", "A-Pa55", None),
        // Another item's id on this page.
        (GITHUB, "ana", "C-Pa55", Some(&b.id)),
        // An update of an item the check would not pick.
        (GITHUB, "bob", "C-Pa55", Some(&a.id)),
        // A new login dressed as an update.
        ("https://new.example.com/", "ana", "C-Pa55", Some(&a.id)),
    ];
    for (url, user, pw, id) in tries {
        assert_eq!(
            vault.save_login(url, "", user, pw, id, true).err(),
            busy,
            "{url} {user} {id:?}"
        );
    }
    // A new login for a user who has one already.
    assert_eq!(
        vault
            .save_login(GITHUB, "", "ana", "C-Pa55", None, true)
            .err(),
        busy
    );
    for bad in ["", "javascript:alert(1)", "file:///C:/x"] {
        assert!(vault
            .save_login(bad, "", "ana", "C-Pa55", None, true)
            .is_err());
    }
    assert_eq!(
        vault.save_login(GITHUB, "", "ana", "", None, true).err(),
        Some(Error::Invalid("login"))
    );
    assert_eq!(password(&mut vault, &a.id), "A-Pa55");
    assert_eq!(password(&mut vault, &b.id), "B-Pa55");
    assert_eq!(vault.items().len(), 2);
}

#[test]
fn an_automatic_save_is_taken_back_within_two_minutes() {
    let (f, mut vault) = open_vault();
    let new = vault
        .save_login(GITHUB, "", "ana", "New-Pa55", None, true)
        .unwrap();
    let undo = new.undo.unwrap();
    vault.undo(&undo).unwrap();
    assert_eq!(vault.item(&new.id).err(), Some(Error::NotFound));
    assert!(vault.items().is_empty(), "gone for good, not in the trash");
    assert_eq!(vault.undo(&undo).err(), Some(Error::Invalid("undo")));

    // An update goes back to the password and username before it.
    let item = vault
        .save_item(login("GitHub", "https://github.com", "ana", "Old-Pa55"))
        .unwrap();
    vault.remember_generated(Some(GITHUB), "Gen-Pa55").unwrap();
    let updated = vault
        .save_login(GITHUB, "", "ana", "Gen-Pa55", Some(&item.id), true)
        .unwrap();
    vault.undo(updated.undo.as_ref().unwrap()).unwrap();
    let back = vault.item(&item.id).unwrap();
    assert_eq!(back, item);
    assert_eq!(password(&mut vault, &item.id), "Old-Pa55");
    assert_eq!(auto_mark(&vault, &item.id), None);

    // Too late.
    let late = vault
        .save_login(
            "https://late.example.com/",
            "",
            "me",
            "Late-Pa55",
            None,
            true,
        )
        .unwrap();
    f.clock.advance(2 * MINUTE + 1);
    assert_eq!(
        vault.undo(late.undo.as_ref().unwrap()).err(),
        Some(Error::Invalid("undo"))
    );
    assert!(vault.item(&late.id).is_ok());
}

#[test]
fn an_undo_never_overrides_the_owner() {
    let (f, mut vault) = open_vault();
    // Edited by the owner since.
    let edited = vault
        .save_login(GITHUB, "", "ana", "New-Pa55", None, true)
        .unwrap();
    let mut edit = login("Mine now", "https://github.com", "ana", "New-Pa55");
    edit.id = Some(edited.id.clone());
    vault.save_item(edit).unwrap();
    assert_eq!(
        vault.undo(edited.undo.as_ref().unwrap()).err(),
        Some(Error::Invalid("undo"))
    );
    assert_eq!(vault.item(&edited.id).unwrap().title, "Mine now");

    // Moved to the trash since.
    let trashed = vault
        .save_login("https://a-site.com/", "", "me", "A-Pa55", None, true)
        .unwrap();
    vault.delete_item(&trashed.id).unwrap();
    assert_eq!(
        vault.undo(trashed.undo.as_ref().unwrap()).err(),
        Some(Error::Invalid("undo"))
    );
    vault.restore_item(&trashed.id).unwrap();
    assert_eq!(
        vault.undo(trashed.undo.as_ref().unwrap()).err(),
        Some(Error::Invalid("undo")),
        "restoring is an edit too"
    );

    // The vault was locked since.
    let before_lock = vault
        .save_login("https://b-site.com/", "", "me", "B-Pa55", None, true)
        .unwrap();
    drop(vault.lock());
    let mut vault = f.unlock();
    assert_eq!(
        vault.undo(before_lock.undo.as_ref().unwrap()).err(),
        Some(Error::Invalid("undo"))
    );
    assert!(vault.item(&before_lock.id).is_ok());
}

#[test]
fn undos_unwind_in_order() {
    let (f, mut vault) = open_vault();
    let first = vault
        .save_login(GITHUB, "", "ana", "Typo-Pa55", None, true)
        .unwrap();
    f.clock.advance(1000);
    let second = vault
        .save_login(GITHUB, "", "ana", "Right-Pa55", Some(&first.id), true)
        .unwrap();
    let (first, second) = (first.undo.unwrap(), second.undo.unwrap());
    assert_eq!(second.at(), first.at() + 1000);
    // The older one waits until the newer one is spent.
    assert_eq!(vault.undo(&first).err(), Some(Error::Invalid("undo")));
    vault.undo(&second).unwrap();
    assert_eq!(password(&mut vault, first.id()), "Typo-Pa55");
    assert_eq!(vault.reveal_history(first.id()).unwrap().len(), 0);
    vault.undo(&first).unwrap();
    assert_eq!(vault.item(first.id()).err(), Some(Error::NotFound));
}

#[test]
fn emails_offer_the_addresses_used_most() {
    let (f, mut vault) = open_vault();
    let mut add = |url: &str, user: &str| {
        f.clock.advance(1000);
        vault.save_item(login("x", url, user, "Pa55-word")).unwrap()
    };
    add("https://a.com", "ana@example.com");
    add("https://b.com", "bob@example.com");
    add("https://c.com", "ana@example.com");
    add("https://d.com", "Ana@Example.com");
    add("https://e.com", "not-an-address");
    add("https://f.com", "me@example.com");
    add("https://k.com", "me@example.com");
    add("https://g.com", "cid@example.com");
    add("https://h.com", "dee@example.com");
    add("https://i.com", "eve@example.com");
    let gone = add("https://j.com", "zed@example.com");
    vault.delete_item(&gone.id).unwrap();
    vault
        .save_item(ItemInput {
            kind: ItemKind::Note,
            urls: vec![],
            password: Patch::Keep,
            ..login("note", "", "note@example.com", "")
        })
        .unwrap();
    patch(
        &mut vault,
        SettingsPatch {
            default_email: Some(" ME@example.com ".into()),
            ..Default::default()
        },
    );
    assert_eq!(vault.settings().default_email, "ME@example.com");
    let found = vault.emails("https://new.example.com/signup").unwrap();
    assert_eq!(found.default.as_deref(), Some("ME@example.com"));
    assert_eq!(
        found.emails,
        [
            "Ana@Example.com",
            "eve@example.com",
            "dee@example.com",
            "cid@example.com"
        ]
    );
    assert!(vault.emails("javascript:alert(1)").is_err());
    assert_eq!(
        vault
            .set_settings(&SettingsPatch {
                default_email: Some("not an address".into()),
                ..Default::default()
            })
            .err(),
        Some(Error::Invalid("defaultEmail"))
    );
    patch(
        &mut vault,
        SettingsPatch {
            default_email: Some(String::new()),
            ..Default::default()
        },
    );
    let found = vault.emails("https://new.example.com/").unwrap();
    assert_eq!(found.default, None);
    assert_eq!(
        found.emails,
        [
            "Ana@Example.com",
            "me@example.com",
            "eve@example.com",
            "dee@example.com"
        ]
    );
}

#[test]
fn recent_passwords_are_kept_sealed_for_thirty_days() {
    let (f, mut vault) = open_vault();
    vault
        .remember_generated(Some("https://www.github.com/join"), "Gen-Pa55-A")
        .unwrap();
    f.clock.advance(1000);
    vault.remember_generated(None, "Gen-Pa55-B").unwrap();
    let list = vault.generated();
    assert_eq!(
        list.iter().map(|g| g.host.as_str()).collect::<Vec<_>>(),
        ["", "github.com"]
    );
    assert_eq!(
        vault.reveal_generated(&list[1].id).unwrap().as_str(),
        "Gen-Pa55-A"
    );
    // The same password for the same host moves up instead of repeating.
    f.clock.advance(1000);
    vault
        .remember_generated(Some("https://github.com/"), "Gen-Pa55-A")
        .unwrap();
    let list = vault.generated();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].host, "github.com");
    // Sealed on disk, and still there after a lock.
    let bytes = f.file();
    assert!(!bytes.windows(10).any(|w| w == b"Gen-Pa55-A"));
    drop(vault.lock());
    let mut vault = f.unlock();
    assert_eq!(vault.generated().len(), 2);

    for bad in [String::new(), "x".repeat(4097)] {
        assert_eq!(
            vault.remember_generated(None, &bad).err(),
            Some(Error::Invalid("password"))
        );
    }
    assert!(vault
        .remember_generated(Some("javascript:alert(1)"), "Gen-Pa55-C")
        .is_err());
    assert_eq!(
        vault.reveal_generated("no-such-id").err(),
        Some(Error::NotFound)
    );

    // At most fifty, newest first.
    for n in 0..55 {
        vault
            .remember_generated(None, &format!("Many-Pa55-{n}"))
            .unwrap();
    }
    let list = vault.generated();
    assert_eq!(list.len(), 50);
    let newest = list[0].id.clone();
    assert_eq!(
        vault.reveal_generated(&newest).unwrap().as_str(),
        "Many-Pa55-54"
    );

    // Thirty days later they are gone, from the list and from the file.
    f.clock.advance(30 * DAY + 1);
    assert!(vault.generated().is_empty());
    assert_eq!(vault.reveal_generated(&newest).err(), Some(Error::NotFound));
    vault
        .save_item(login("x", "https://x.com", "me", "pw"))
        .unwrap();
    assert!(vault.core.contents.generated.is_empty());

    vault.remember_generated(None, "Gen-Pa55-D").unwrap();
    vault.clear_generated().unwrap();
    assert!(vault.generated().is_empty());
}

#[test]
fn recent_passwords_follow_the_code_policy() {
    let (f, mut vault) = Fixture::new();
    vault.remember_generated(None, "Gen-Pa55").unwrap();
    let id = vault.generated()[0].id.clone();
    patch(
        &mut vault,
        SettingsPatch {
            code_for_secrets: Some(CodePolicy::Always),
            ..Default::default()
        },
    );
    assert_eq!(vault.reveal_generated(&id).err(), Some(Error::CodeRequired));
    vault.confirm_code(&f.next_code()).unwrap();
    assert_eq!(vault.reveal_generated(&id).unwrap().as_str(), "Gen-Pa55");
    assert_eq!(vault.reveal_generated(&id).err(), Some(Error::CodeRequired));
}

#[test]
fn the_vaults_own_recovery_key_is_not_a_recent_password() {
    let (f, mut vault) = open_vault();
    let spaced = f.recovery.replace('-', " ").to_lowercase();
    for key in [f.recovery.clone(), f.recovery.replace('-', ""), spaced] {
        vault.remember_generated(None, &key).unwrap();
    }
    assert!(vault.generated().is_empty());
    // Someone else's key is just text.
    vault
        .remember_generated(None, "97ZQ-HJV8-Y88Q-Y5MT-ZPTE-NZ63-80EQ-Z3V3")
        .unwrap();
    assert_eq!(vault.generated().len(), 1);
}
