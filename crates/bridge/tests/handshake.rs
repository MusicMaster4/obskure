//! The server and client state machines against each other and against hostile input.

mod common;

use common::{
    client_events, client_sends, deliver, json, pump, sends, server, FixedEntropy, MemKeyring,
};
use obskure_bridge::client::{Client, ClientError, ClientEvent};
use obskure_bridge::crypto::{
    commitment, open, pairing_code, proof_mac, seal, session_keys, transcript, verify_challenge,
    EphemeralKey, Nonce, PairKey, SessionKeys,
};
use obskure_bridge::ops::{CopyField, ErrorCode, Push, Reply, Request, Secret};
use obskure_bridge::server::{CloseReason, Output, ReplyError, Server, MAX_PENDING};
use obskure_bridge::wire::{AppFrame, ExtFrame};
use obskure_bridge::PAIRING_TTL_MS;
use serde_json::{json, Value};

const NOW: u64 = 1_700_000_000_000;

fn app_frame(bytes: &[u8]) -> AppFrame {
    AppFrame::from_json(bytes).expect("valid app frame")
}

fn closed_with(outputs: &[Output], reason: CloseReason) -> bool {
    matches!(outputs.last(), Some(Output::Close(r)) if *r == reason)
}

fn no_requests(outputs: &[Output]) -> bool {
    !outputs.iter().any(|o| matches!(o, Output::Request(_)))
}

/// Pairs a fresh client with a fresh server and stores the key. Both end ready for `hello`.
fn paired() -> (Server, Client, MemKeyring, String) {
    let mut server = server();
    let mut client = Client::new("1.0.4", None);
    let mut keyring = MemKeyring::default();

    let trace = pump(&mut server, &mut client, &keyring, NOW, |c| {
        c.hello().unwrap()
    });
    assert!(matches!(trace.client[..], [ClientEvent::Unpaired { .. }]));

    let trace = pump(&mut server, &mut client, &keyring, NOW, |c| {
        c.pair().unwrap()
    });
    let [Output::Pairing(prompt)] = &trace.server[..] else {
        panic!("{:?}", trace.server)
    };
    let [ClientEvent::Code(code)] = &trace.client[..] else {
        panic!("{:?}", trace.client)
    };
    assert_eq!(&prompt.code, code, "both sides show the same code");
    assert_eq!(prompt.browser, "chrome");
    assert_eq!(prompt.expires_at, NOW + PAIRING_TTL_MS);
    assert_eq!(server.deadline(), Some(NOW + PAIRING_TTL_MS));

    let out = server.answer(true, NOW + 1000);
    let Output::Paired(new) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(new.browser, "chrome");
    assert_eq!(new.id.len(), 32);
    assert!(new.id.bytes().all(|b| b.is_ascii_hexdigit()));
    keyring.keys.insert(new.id.clone(), new.key.clone());
    let id = new.id.clone();
    let (rest, events, _) = deliver(out, &mut client);
    assert!(matches!(
        rest[..],
        [Output::Paired(_), Output::PairingClosed]
    ));
    assert_eq!(events, vec![ClientEvent::Paired(id.clone())]);
    assert_eq!(
        client.pairing().unwrap().key.expose(),
        keyring.keys[&id].expose()
    );
    assert_eq!(server.deadline(), None);
    (server, client, keyring, id)
}

fn session() -> (Server, Client, MemKeyring, String) {
    let (mut server, mut client, keyring, id) = paired();
    let trace = pump(&mut server, &mut client, &keyring, NOW, |c| {
        c.hello().unwrap()
    });
    assert_eq!(trace.client, vec![ClientEvent::Session]);
    let [Output::Session { id: sid, ext }] = &trace.server[..] else {
        panic!("{:?}", trace.server)
    };
    assert_eq!((sid.as_str(), ext.as_str()), (id.as_str(), "1.0.4"));
    assert_eq!(server.session_id(), Some(id.as_str()));
    assert!(client.is_session());
    (server, client, keyring, id)
}

/// The extension side done by hand, to send what a well-behaved client never would.
struct Raw {
    keys: SessionKeys,
    sent: u64,
    received: u64,
}

impl Raw {
    fn m(&mut self, plain: &[u8]) -> Vec<u8> {
        let d = seal(&self.keys.e2a, self.sent, plain);
        self.sent += 1;
        ExtFrame::M { d }.to_json()
    }

    fn open(&mut self, frame: &[u8]) -> Value {
        let AppFrame::M { d } = app_frame(frame) else {
            panic!("not a session frame")
        };
        let plain = open(&self.keys.a2e, self.received, &d).expect("decrypts");
        self.received += 1;
        json(&plain)
    }
}

fn known_keyring() -> (MemKeyring, PairKey) {
    let key = PairKey::from_bytes([0x42; 32]);
    let mut keyring = MemKeyring::default();
    keyring.keys.insert("known".into(), key.clone());
    (keyring, key)
}

fn raw_session(server: &mut Server, keyring: &MemKeyring, key: &PairKey) -> Raw {
    let nonce_e = [0x11u8; 32];
    let hello = ExtFrame::Hello {
        v: 1,
        ext: "1.0.4".into(),
        id: Some("known".into()),
        nonce: nonce_e,
    };
    let out = server.on_frame(&hello.to_json(), NOW, keyring);
    let AppFrame::Challenge { nonce, mac } = app_frame(&sends(&out)[0]) else {
        panic!("{out:?}")
    };
    assert!(verify_challenge(key, &nonce_e, &nonce, &mac));
    let out = server.on_frame(
        &ExtFrame::Proof {
            mac: proof_mac(key, &nonce_e, &nonce),
        }
        .to_json(),
        NOW,
        keyring,
    );
    assert_eq!(app_frame(&sends(&out)[0]), AppFrame::Session);
    Raw {
        keys: session_keys(key, &nonce_e, &nonce),
        sent: 0,
        received: 0,
    }
}

// Happy paths

#[test]
fn pairing_then_session_then_requests() {
    let (mut server, mut client, keyring, _) = session();

    let (i, frame) = client.request(&Request::Status).unwrap();
    let out = server.on_frame(&frame, NOW, &keyring);
    let [Output::Request(incoming)] = &out[..] else {
        panic!("{out:?}")
    };
    assert_eq!((incoming.i(), incoming.request()), (i, &Request::Status));
    let status = Reply::Status {
        version: "0.1.0".into(),
        ext: "1.0.4".into(),
        count: 2,
        autofill: false,
    };
    let (_, events, _) = deliver(server.reply(i, Ok(status.clone())).unwrap(), &mut client);
    assert_eq!(
        events,
        vec![ClientEvent::Reply {
            i,
            result: Ok(status)
        }]
    );

    let fill = Request::Fill {
        id: "item".into(),
        url: "https://github.com/login".into(),
    };
    let (i, frame) = client.request(&fill).unwrap();
    let out = server.on_frame(&frame, NOW, &keyring);
    let [Output::Request(incoming)] = &out[..] else {
        panic!("{out:?}")
    };
    assert_eq!(incoming.request(), &fill);
    let reply = Reply::Fill {
        username: "me".into(),
        password: Secret::new("p\"w\\d"),
        otp: Some(Secret::new("123456")),
    };
    let (_, events, _) = deliver(server.reply(i, Ok(reply.clone())).unwrap(), &mut client);
    assert_eq!(
        events,
        vec![ClientEvent::Reply {
            i,
            result: Ok(reply)
        }]
    );

    let (i, frame) = client
        .request(&Request::Copy {
            id: "x".into(),
            field: CopyField::Otp,
        })
        .unwrap();
    server.on_frame(&frame, NOW, &keyring);
    let (_, events, _) = deliver(
        server.reply(i, Err(ErrorCode::NotFound)).unwrap(),
        &mut client,
    );
    assert_eq!(
        events,
        vec![ClientEvent::Reply {
            i,
            result: Err(ErrorCode::NotFound)
        }]
    );

    for push in [
        Push::Items,
        Push::Update {
            ext: "1.1.0".into(),
        },
    ] {
        let (_, events, _) = deliver(server.push(&push), &mut client);
        assert_eq!(events, vec![ClientEvent::Push(push)]);
    }
}

#[test]
fn replies_can_come_out_of_order() {
    let (mut server, mut client, keyring, _) = session();
    let (a, fa) = client.request(&Request::Search { q: "".into() }).unwrap();
    let (b, fb) = client
        .request(&Request::Generate {
            length: Some(24),
            symbols: Some(true),
            url: None,
        })
        .unwrap();
    server.on_frame(&fa, NOW, &keyring);
    server.on_frame(&fb, NOW, &keyring);
    let gen = Reply::Generate {
        password: Secret::new("x".repeat(24)),
    };
    let (_, events, _) = deliver(server.reply(b, Ok(gen.clone())).unwrap(), &mut client);
    assert_eq!(
        events,
        vec![ClientEvent::Reply {
            i: b,
            result: Ok(gen)
        }]
    );
    let (_, events, _) = deliver(
        server
            .reply(a, Ok(Reply::Search { items: vec![] }))
            .unwrap(),
        &mut client,
    );
    assert_eq!(
        events,
        vec![ClientEvent::Reply {
            i: a,
            result: Ok(Reply::Search { items: vec![] })
        }]
    );
}

#[test]
fn unknown_or_missing_id_is_unpaired() {
    let (keyring, _) = known_keyring();
    for id in [None, Some("other".to_string()), Some("k".repeat(65))] {
        let mut s = server();
        let hello = ExtFrame::Hello {
            v: 1,
            ext: "1.0.4".into(),
            id,
            nonce: [1; 32],
        };
        let out = s.on_frame(&hello.to_json(), NOW, &keyring);
        assert_eq!(
            app_frame(&sends(&out)[0]),
            AppFrame::Unpaired {
                app: "0.1.0".into(),
                ext: "1.0.4".into()
            }
        );
    }
}

#[test]
fn open_is_allowed_in_every_state() {
    let (keyring, _) = known_keyring();
    let open = ExtFrame::Open.to_json();
    let check = |s: &mut Server| {
        let out = s.on_frame(&open, NOW, &keyring);
        assert!(matches!(out[..], [Output::Open]), "{out:?}");
    };
    let mut s = server();
    check(&mut s);
    let mut c = Client::new("1.0.4", None);
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    check(&mut s);
    let out = s.on_frame(&c.pair().unwrap(), NOW, &keyring);
    check(&mut s);
    let (_, _, replies) = deliver(out, &mut c);
    s.on_frame(&replies[0], NOW, &keyring);
    check(&mut s);
    let locked = MemKeyring {
        locked: true,
        ..Default::default()
    };
    let mut s = server();
    assert!(matches!(
        s.on_frame(&open, NOW, &locked)[..],
        [Output::Open]
    ));
    let (mut s, _, keyring, _) = session();
    assert!(matches!(
        s.on_frame(&open, NOW, &keyring)[..],
        [Output::Open]
    ));
    assert!(s.session_id().is_some());
}

// Pairing refused

#[test]
fn denied_pairing() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    let out = s.answer(false, NOW);
    assert!(closed_with(&out, CloseReason::Denied));
    let (rest, events, _) = deliver(out, &mut c);
    assert!(matches!(
        rest[..],
        [Output::PairingClosed, Output::Close(CloseReason::Denied)]
    ));
    assert_eq!(events, vec![ClientEvent::Denied]);
    assert!(c.pairing().is_none());
    assert!(s.is_closed());
    assert!(
        s.on_frame(&c.open(), NOW, &keyring).is_empty(),
        "nothing after close"
    );
}

/// The user compares codes, sees they differ, and denies: no key is ever handed out.
#[test]
fn wrong_code_is_denied_and_nothing_is_stored() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    let trace = pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    let [Output::Pairing(prompt)] = &trace.server[..] else {
        panic!()
    };
    let typo = if prompt.code == "000 000" {
        "000 001"
    } else {
        "000 000"
    };
    assert_ne!(prompt.code, typo);
    let out = s.answer(false, NOW);
    assert!(!out.iter().any(|o| matches!(o, Output::Paired(_))));
    let (_, events, _) = deliver(out, &mut c);
    assert_eq!(events, vec![ClientEvent::Denied]);
}

#[test]
fn pairing_expires_by_tick() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    assert!(s.tick(NOW + PAIRING_TTL_MS - 1).is_empty());
    let out = s.tick(NOW + PAIRING_TTL_MS);
    assert!(closed_with(&out, CloseReason::Expired));
    let (rest, events, _) = deliver(out, &mut c);
    assert!(matches!(
        rest[..],
        [Output::PairingClosed, Output::Close(CloseReason::Expired)]
    ));
    assert_eq!(events, vec![ClientEvent::Denied]);
}

#[test]
fn late_allow_is_refused() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    let out = s.answer(true, NOW + PAIRING_TTL_MS);
    assert!(closed_with(&out, CloseReason::Expired));
    assert!(!out.iter().any(|o| matches!(o, Output::Paired(_))));
}

#[test]
fn pair_open_after_expiry_is_refused() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    let out = s.on_frame(&c.pair().unwrap(), NOW, &keyring);
    let (_, _, replies) = deliver(out, &mut c);
    // Not expired yet when the key is pending, so tick before answers nothing.
    assert!(s.tick(NOW + 5).is_empty());
    let out = s.on_frame(&replies[0], NOW + PAIRING_TTL_MS, &keyring);
    assert!(closed_with(&out, CloseReason::Expired));
    assert_eq!(app_frame(&sends(&out)[0]), AppFrame::Denied);
    assert!(
        !out.iter().any(|o| matches!(o, Output::PairingClosed)),
        "no prompt was showing"
    );
}

#[test]
fn answer_without_a_prompt_does_nothing() {
    let mut s = server();
    assert!(s.answer(true, NOW).is_empty());
    let (mut s, ..) = session();
    assert!(s.answer(true, NOW).is_empty());
    assert!(s.tick(u64::MAX).is_empty());
}

#[test]
fn dropping_the_connection_closes_the_prompt() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    assert!(matches!(s.disconnect()[..], [Output::PairingClosed]));
    assert!(s.disconnect().is_empty());
}

// Commitment and keys

#[test]
fn pair_open_must_match_the_commitment() {
    let keyring = MemKeyring::default();
    let start = |s: &mut Server, commit: [u8; 32]| {
        s.on_frame(
            &ExtFrame::Hello {
                v: 1,
                ext: "1".into(),
                id: None,
                nonce: [0; 32],
            }
            .to_json(),
            NOW,
            &keyring,
        );
        s.on_frame(&ExtFrame::Pair { commit }.to_json(), NOW, &keyring);
    };
    let real = EphemeralKey::from_secret_bytes(&[5; 32]).unwrap();
    let other = EphemeralKey::from_secret_bytes(&[6; 32]).unwrap();
    let nonce: Nonce = [9; 32];
    let commit = commitment(real.public(), &nonce);

    for (public, nonce) in [(*real.public(), [8u8; 32]), (*other.public(), nonce)] {
        let mut s = server();
        start(&mut s, commit);
        let out = s.on_frame(
            &ExtFrame::PairOpen { public, nonce }.to_json(),
            NOW,
            &keyring,
        );
        assert!(closed_with(&out, CloseReason::Commitment), "{out:?}");
        assert!(sends(&out).is_empty());
    }

    let mut s = server();
    start(&mut s, commit);
    let out = s.on_frame(
        &ExtFrame::PairOpen {
            public: *real.public(),
            nonce,
        }
        .to_json(),
        NOW,
        &keyring,
    );
    assert!(matches!(out[..], [Output::Pairing(_)]));
}

#[test]
fn invalid_public_keys_are_refused() {
    let keyring = MemKeyring::default();
    let mut bad = *EphemeralKey::from_secret_bytes(&[5; 32]).unwrap().public();
    bad[64] ^= 1;
    let nonce: Nonce = [9; 32];
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    s.on_frame(
        &ExtFrame::Pair {
            commit: commitment(&bad, &nonce),
        }
        .to_json(),
        NOW,
        &keyring,
    );
    let out = s.on_frame(
        &ExtFrame::PairOpen { public: bad, nonce }.to_json(),
        NOW,
        &keyring,
    );
    assert!(closed_with(&out, CloseReason::BadKey));

    // A compressed key does not even parse: the field must be 65 bytes.
    let compressed = format!(
        r#"{{"t":"pair_open","pub":"{}","nonce":"{}"}}"#,
        b64(&[2u8; 33]),
        b64(&nonce)
    );
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    s.on_frame(&ExtFrame::Pair { commit: [0; 32] }.to_json(), NOW, &keyring);
    assert!(closed_with(
        &s.on_frame(compressed.as_bytes(), NOW, &keyring),
        CloseReason::Malformed
    ));

    // And the client refuses a bad app key.
    let mut c = Client::new("1.0.4", None);
    let mut s = server();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    c.pair().unwrap();
    let frame = AppFrame::PairKey { public: bad, nonce }.to_json();
    assert_eq!(c.on_frame(&frame), Err(ClientError::BadKey));
    assert!(c.is_closed());
}

fn b64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A man in the middle replaces both public keys with its own. Each honest side then
/// derives a transcript with a key it never saw from the other, so the codes differ and
/// the user denies.
#[test]
fn mitm_swapping_keys_shows_different_codes() {
    let keyring = MemKeyring::default();
    let mut app = Server::with_entropy(
        common::config(),
        FixedEntropy::boxed(vec![vec![0x31; 32], vec![0x32; 32]]),
    );
    assert!(app.on_frame(&common::header(), NOW, &keyring).is_empty());
    let mut ext = Client::with_entropy(
        "1.0.4",
        None,
        FixedEntropy::boxed(vec![vec![0x21; 32], vec![0x22; 32], vec![0x23; 32]]),
    );
    // The attacker runs a client towards the app and a fake app towards the extension.
    let mut to_app = Client::with_entropy(
        "1.0.4",
        None,
        FixedEntropy::boxed(vec![vec![0x41; 32], vec![0x42; 32], vec![0x43; 32]]),
    );
    let mut to_ext = Server::with_entropy(
        common::config(),
        FixedEntropy::boxed(vec![vec![0x51; 32], vec![0x52; 32]]),
    );
    assert!(to_ext.on_frame(&common::header(), NOW, &keyring).is_empty());

    pump(&mut to_ext, &mut ext, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut app, &mut to_app, &keyring, NOW, |c| c.hello().unwrap());

    let ext_side = pump(&mut to_ext, &mut ext, &keyring, NOW, |c| c.pair().unwrap());
    let app_side = pump(&mut app, &mut to_app, &keyring, NOW, |c| c.pair().unwrap());
    let [ClientEvent::Code(ext_code)] = &ext_side.client[..] else {
        panic!()
    };
    let [Output::Pairing(app_prompt)] = &app_side.server[..] else {
        panic!()
    };
    assert_ne!(ext_code, &app_prompt.code);
}

/// A man in the middle that keeps the extension's commitment cannot swap its key later.
#[test]
fn mitm_reusing_the_commitment_is_caught() {
    let keyring = MemKeyring::default();
    let mut app = server();
    let mut ext = Client::new("1.0.4", None);
    let mut fake_app = server();
    pump(&mut fake_app, &mut ext, &keyring, NOW, |c| {
        c.hello().unwrap()
    });
    app.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );

    let pair = ext.pair().unwrap();
    // Forward the real commitment to the app.
    let out = app.on_frame(&pair, NOW, &keyring);
    let AppFrame::PairKey {
        public: pub_a,
        nonce: nonce_a,
    } = app_frame(&sends(&out)[0])
    else {
        panic!()
    };
    // Show the extension the attacker's key instead.
    let attacker = EphemeralKey::from_secret_bytes(&[7; 32]).unwrap();
    let outputs = ext
        .on_frame(
            &AppFrame::PairKey {
                public: *attacker.public(),
                nonce: nonce_a,
            }
            .to_json(),
        )
        .unwrap();
    let ExtFrame::PairOpen {
        public: pub_e,
        nonce: nonce_e,
    } = ExtFrame::from_json(&client_sends(&outputs)[0]).unwrap()
    else {
        panic!()
    };
    // Sending the attacker's own key to the app breaks the commitment.
    let out = app.on_frame(
        &ExtFrame::PairOpen {
            public: *attacker.public(),
            nonce: nonce_e,
        }
        .to_json(),
        NOW,
        &keyring,
    );
    assert!(closed_with(&out, CloseReason::Commitment));
    // Relaying the extension's real key instead gives codes that do not match.
    let ext_code = pairing_code(&transcript(&pub_e, &nonce_e, attacker.public(), &nonce_a));
    let app_code = pairing_code(&transcript(&pub_e, &nonce_e, &pub_a, &nonce_a));
    let [ClientEvent::Code(shown)] = &client_events(&outputs)[..] else {
        panic!()
    };
    assert_eq!(shown, &ext_code);
    assert_ne!(ext_code, app_code);
}

// Challenge and proof

#[test]
fn wrong_proof_closes() {
    let (keyring, key) = known_keyring();
    let mut s = server();
    let nonce_e = [3u8; 32];
    let out = s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: Some("known".into()),
            nonce: nonce_e,
        }
        .to_json(),
        NOW,
        &keyring,
    );
    let AppFrame::Challenge { nonce, mac } = app_frame(&sends(&out)[0]) else {
        panic!()
    };
    // The app's own mac reflected back, a mac with the wrong key and a flipped bit all fail.
    let wrong_key = PairKey::from_bytes([0x43; 32]);
    let mut flipped = proof_mac(&key, &nonce_e, &nonce);
    flipped[0] ^= 1;
    for mac in [mac, proof_mac(&wrong_key, &nonce_e, &nonce), flipped] {
        let mut s2 = server();
        let out = s2.on_frame(
            &ExtFrame::Hello {
                v: 1,
                ext: "1".into(),
                id: Some("known".into()),
                nonce: nonce_e,
            }
            .to_json(),
            NOW,
            &keyring,
        );
        assert_eq!(sends(&out).len(), 1);
        let out = s2.on_frame(&ExtFrame::Proof { mac }.to_json(), NOW, &keyring);
        assert!(closed_with(&out, CloseReason::Proof));
        assert!(s2.session_id().is_none());
    }
    let out = s.on_frame(
        &ExtFrame::Proof {
            mac: proof_mac(&key, &nonce_e, &nonce),
        }
        .to_json(),
        NOW,
        &keyring,
    );
    assert!(matches!(out[..], [Output::Send(_), Output::Session { .. }]));
}

#[test]
fn replayed_proof_fails_against_a_new_challenge() {
    let (keyring, key) = known_keyring();
    let nonce_e = [3u8; 32];
    let hello = ExtFrame::Hello {
        v: 1,
        ext: "1".into(),
        id: Some("known".into()),
        nonce: nonce_e,
    }
    .to_json();
    let mut first = server();
    let out = first.on_frame(&hello, NOW, &keyring);
    let AppFrame::Challenge { nonce, .. } = app_frame(&sends(&out)[0]) else {
        panic!()
    };
    let old_proof = ExtFrame::Proof {
        mac: proof_mac(&key, &nonce_e, &nonce),
    }
    .to_json();

    let mut second = server();
    second.on_frame(&hello, NOW, &keyring);
    assert!(closed_with(
        &second.on_frame(&old_proof, NOW, &keyring),
        CloseReason::Proof
    ));
}

#[test]
fn client_checks_the_challenge() {
    let (_, mut client, keyring, _) = paired();
    let mut s = server();
    let out = s.on_frame(&client.hello().unwrap(), NOW, &keyring);
    let AppFrame::Challenge { nonce, mut mac } = app_frame(&sends(&out)[0]) else {
        panic!()
    };
    mac[5] ^= 0x80;
    assert_eq!(
        client.on_frame(&AppFrame::Challenge { nonce, mac }.to_json()),
        Err(ClientError::BadChallenge)
    );
    assert!(client.is_closed());
}

#[test]
fn client_without_pairing_refuses_a_challenge() {
    let mut c = Client::new("1.0.4", None);
    c.hello().unwrap();
    assert_eq!(
        c.on_frame(
            &AppFrame::Challenge {
                nonce: [0; 32],
                mac: [0; 32]
            }
            .to_json()
        ),
        Err(ClientError::Unexpected)
    );
}

// Session integrity

#[test]
fn tampered_session_frames_close() {
    for position in [0usize, 10, usize::MAX] {
        let (mut server, mut client, keyring, _) = session();
        let (_, frame) = client.request(&Request::Status).unwrap();
        let ExtFrame::M { mut d } = ExtFrame::from_json(&frame).unwrap() else {
            panic!()
        };
        let at = position.min(d.len() - 1);
        d[at] ^= 1;
        let out = server.on_frame(&ExtFrame::M { d }.to_json(), NOW, &keyring);
        assert!(
            closed_with(&out, CloseReason::Tampered) && no_requests(&out),
            "{out:?}"
        );
    }
    let (mut server, mut client, keyring, _) = session();
    let (_, frame) = client.request(&Request::Status).unwrap();
    let ExtFrame::M { mut d } = ExtFrame::from_json(&frame).unwrap() else {
        panic!()
    };
    d.truncate(10);
    let out = server.on_frame(&ExtFrame::M { d }.to_json(), NOW, &keyring);
    assert!(closed_with(&out, CloseReason::Tampered) && no_requests(&out));
}

#[test]
fn client_refuses_tampered_replies() {
    let (mut server, mut client, keyring, _) = session();
    let (i, frame) = client.request(&Request::Lock).unwrap();
    server.on_frame(&frame, NOW, &keyring);
    let out = server.reply(i, Ok(Reply::Lock {})).unwrap();
    let AppFrame::M { mut d } = app_frame(&sends(&out)[0]) else {
        panic!()
    };
    d[0] ^= 1;
    assert_eq!(
        client.on_frame(&AppFrame::M { d }.to_json()),
        Err(ClientError::Tampered)
    );
}

#[test]
fn replayed_message_closes() {
    let (mut server, mut client, keyring, _) = session();
    let (i, frame) = client.request(&Request::Status).unwrap();
    assert!(matches!(
        server.on_frame(&frame, NOW, &keyring)[..],
        [Output::Request(_)]
    ));
    server.reply(i, Err(ErrorCode::Busy)).unwrap();
    let out = server.on_frame(&frame, NOW, &keyring);
    assert!(closed_with(&out, CloseReason::Tampered) && no_requests(&out));
}

#[test]
fn reordered_messages_close() {
    let (mut server, mut client, keyring, _) = session();
    let (_, first) = client.request(&Request::Status).unwrap();
    let (_, second) = client.request(&Request::Lock).unwrap();
    let out = server.on_frame(&second, NOW, &keyring);
    assert!(closed_with(&out, CloseReason::Tampered) && no_requests(&out));
    assert!(server.on_frame(&first, NOW, &keyring).is_empty());
}

#[test]
fn messages_from_an_earlier_session_do_not_carry_over() {
    let (mut server, mut client, keyring, _) = session();
    let (_, old) = client.request(&Request::Status).unwrap();
    // A new connection with the same pairing derives new keys from new nonces.
    let pairing = client.pairing().cloned();
    let mut server2 = common::server();
    let mut client2 = Client::new("1.0.4", pairing);
    pump(&mut server2, &mut client2, &keyring, NOW, |c| {
        c.hello().unwrap()
    });
    assert!(client2.is_session());
    let out = server2.on_frame(&old, NOW, &keyring);
    assert!(closed_with(&out, CloseReason::Tampered) && no_requests(&out));
    assert!(matches!(
        server.on_frame(&old, NOW, &keyring)[..],
        [Output::Request(_)]
    ));
}

#[test]
fn replies_from_the_app_cannot_be_reflected() {
    let (mut server, mut client, keyring, _) = session();
    let (i, frame) = client.request(&Request::Status).unwrap();
    server.on_frame(&frame, NOW, &keyring);
    let out = server.reply(i, Err(ErrorCode::Locked)).unwrap();
    let AppFrame::M { d } = app_frame(&sends(&out)[0]) else {
        panic!()
    };
    let out = server.on_frame(&ExtFrame::M { d }.to_json(), NOW, &keyring);
    assert!(closed_with(&out, CloseReason::Tampered) && no_requests(&out));
}

// Requests before authentication

#[test]
fn session_messages_before_the_session_close() {
    let (keyring, key) = known_keyring();
    // A message sealed with the right session keys, in case the state machine got sloppy.
    let keys = session_keys(&key, &[0x11; 32], &[0x22; 32]);
    let m = ExtFrame::M {
        d: seal(&keys.e2a, 0, br#"{"i":1,"op":"status"}"#),
    }
    .to_json();

    let mut states: Vec<Server> = Vec::new();
    states.push(server()); // AwaitHello
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    states.push(s); // Unpaired
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    s.on_frame(&ExtFrame::Pair { commit: [0; 32] }.to_json(), NOW, &keyring);
    states.push(s); // PairKeySent
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: Some("known".into()),
            nonce: [0x11; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    states.push(s); // Challenged

    for mut s in states {
        let out = s.on_frame(&m, NOW, &keyring);
        assert!(
            closed_with(&out, CloseReason::Unexpected) && no_requests(&out),
            "{out:?}"
        );
        assert!(s.is_closed());
    }

    // While the user looks at the code.
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    let out = s.on_frame(&m, NOW, &keyring);
    assert!(matches!(
        out[..],
        [
            Output::PairingClosed,
            Output::Close(CloseReason::Unexpected)
        ]
    ));

    // Before the host header, nothing is even parsed as a protocol frame.
    let mut s = Server::new(common::config());
    assert!(closed_with(
        &s.on_frame(&m, NOW, &keyring),
        CloseReason::Malformed
    ));

    // And while locked.
    let locked = MemKeyring {
        locked: true,
        ..Default::default()
    };
    let mut s = server();
    assert!(closed_with(
        &s.on_frame(&m, NOW, &locked),
        CloseReason::Unexpected
    ));
}

#[test]
fn frames_out_of_order_close() {
    let (keyring, _) = known_keyring();
    let commit = ExtFrame::Pair { commit: [0; 32] }.to_json();
    let open = ExtFrame::PairOpen {
        public: [4; 65],
        nonce: [0; 32],
    }
    .to_json();
    let proof = ExtFrame::Proof { mac: [0; 32] }.to_json();
    for frame in [&commit, &open, &proof] {
        let mut s = server();
        assert!(closed_with(
            &s.on_frame(frame, NOW, &keyring),
            CloseReason::Unexpected
        ));
    }
    // A known pairing cannot jump into pairing, and an unpaired one cannot send a proof.
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: Some("known".into()),
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    assert!(closed_with(
        &s.on_frame(&commit, NOW, &keyring),
        CloseReason::Unexpected
    ));
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    assert!(closed_with(
        &s.on_frame(&proof, NOW, &keyring),
        CloseReason::Unexpected
    ));
    // A second pair while one is pending.
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    assert_eq!(sends(&s.on_frame(&commit, NOW, &keyring)).len(), 1);
    assert!(closed_with(
        &s.on_frame(&commit, NOW, &keyring),
        CloseReason::Unexpected
    ));
    // Anything but `m` and `open` in session.
    let (mut s, _, keyring, _) = session();
    assert!(closed_with(
        &s.on_frame(
            &ExtFrame::Hello {
                v: 1,
                ext: "1".into(),
                id: None,
                nonce: [0; 32]
            }
            .to_json(),
            NOW,
            &keyring
        ),
        CloseReason::Unexpected
    ));
}

#[test]
fn unsupported_version_closes() {
    let mut s = server();
    let out = s.on_frame(
        &ExtFrame::Hello {
            v: 2,
            ext: "1".into(),
            id: None,
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &MemKeyring::default(),
    );
    assert!(closed_with(&out, CloseReason::Version));
}

#[test]
fn malformed_frames_close() {
    let keyring = MemKeyring::default();
    let big = format!(
        r#"{{"t":"open","pad":"{}"}}"#,
        "x".repeat(obskure_bridge::frame::MAX_FRAME)
    );
    let cases: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"null".to_vec(),
        b"{".to_vec(),
        b"\xff\xfe\x00".to_vec(),
        br#"{"t":"hello","v":1,"ext":"1","nonce":"AAAA"}"#.to_vec(),
        br#"{"t":"hello","v":1,"ext":"1","nonce":"not base64!"}"#.to_vec(),
        br#"{"t":"hello","v":1,"ext":"","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}"#.to_vec(),
        br#"{"t":"hello","v":1,"ext":"1\u0000","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}"#.to_vec(),
        br#"{"t":"hello","v":-1,"ext":"1","nonce":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}"#.to_vec(),
        br#"{"t":"HELLO"}"#.to_vec(),
        br#"{"t":"pair","commit":"AAAA"}"#.to_vec(),
        br#"{"t":"m","d":5}"#.to_vec(),
        br#"{"t":["open"]}"#.to_vec(),
        big.into_bytes(),
    ];
    for frame in cases {
        let mut s = server();
        let out = s.on_frame(&frame, NOW, &keyring);
        assert!(
            closed_with(&out, CloseReason::Malformed),
            "{:?}",
            String::from_utf8_lossy(&frame[..frame.len().min(80)])
        );
    }
}

#[test]
fn malformed_inner_messages() {
    let (keyring, key) = known_keyring();

    // A parseable `i` with a bad op is answered `invalid` and never reaches the app.
    let mut s = server();
    let mut raw = raw_session(&mut s, &keyring, &key);
    for (n, plain) in [
        &br#"{"i":1,"op":"fly"}"#[..],
        br#"{"i":2,"op":"fill","id":"x"}"#,
        br#"{"i":3}"#,
        br#"{"i":4,"op":"copy","id":"x","field":"notes"}"#,
    ]
    .iter()
    .enumerate()
    {
        let out = s.on_frame(&raw.m(plain), NOW, &keyring);
        assert!(no_requests(&out));
        assert_eq!(
            raw.open(&sends(&out)[0]),
            json!({"i": n + 1, "ok": false, "error": "invalid"})
        );
    }
    let out = s.on_frame(&raw.m(br#"{"i":9,"op":"status","extra":1}"#), NOW, &keyring);
    assert!(
        matches!(out[..], [Output::Request(_)]),
        "unknown fields are ignored"
    );

    // Without a usable `i` there is nobody to answer.
    for plain in [
        &br#"{"op":"status"}"#[..],
        br#"{"i":"1","op":"status"}"#,
        b"[1]",
        b"\xff",
    ] {
        let mut s = server();
        let mut raw = raw_session(&mut s, &keyring, &key);
        let out = s.on_frame(&raw.m(plain), NOW, &keyring);
        assert!(closed_with(&out, CloseReason::Malformed) && no_requests(&out));
    }

    // Reusing an `i` that is still waiting is a protocol error.
    let mut s = server();
    let mut raw = raw_session(&mut s, &keyring, &key);
    s.on_frame(&raw.m(br#"{"i":1,"op":"status"}"#), NOW, &keyring);
    let out = s.on_frame(&raw.m(br#"{"i":1,"op":"lock"}"#), NOW, &keyring);
    assert!(closed_with(&out, CloseReason::Unexpected));
}

#[test]
fn too_many_waiting_requests_are_busy() {
    let (keyring, key) = known_keyring();
    let mut s = server();
    let mut raw = raw_session(&mut s, &keyring, &key);
    for i in 0..MAX_PENDING {
        let out = s.on_frame(
            &raw.m(format!(r#"{{"i":{i},"op":"status"}}"#).as_bytes()),
            NOW,
            &keyring,
        );
        assert!(matches!(out[..], [Output::Request(_)]));
    }
    let out = s.on_frame(&raw.m(br#"{"i":999,"op":"status"}"#), NOW, &keyring);
    assert_eq!(
        raw.open(&sends(&out)[0]),
        json!({"i": 999, "ok": false, "error": "busy"})
    );
    s.reply(0, Err(ErrorCode::Busy)).unwrap();
    let out = s.on_frame(&raw.m(br#"{"i":1000,"op":"status"}"#), NOW, &keyring);
    assert!(matches!(out[..], [Output::Request(_)]));
}

#[test]
fn reply_rules() {
    let mut s = server();
    assert_eq!(
        s.reply(1, Ok(Reply::Lock {})).unwrap_err(),
        ReplyError::NoSession
    );

    let (mut s, mut c, keyring, _) = session();
    assert_eq!(
        s.reply(1, Ok(Reply::Lock {})).unwrap_err(),
        ReplyError::NotPending
    );
    let (i, frame) = c.request(&Request::Status).unwrap();
    s.on_frame(&frame, NOW, &keyring);
    assert_eq!(
        s.reply(i, Ok(Reply::Lock {})).unwrap_err(),
        ReplyError::WrongKind
    );
    // A refused reply leaves the request waiting.
    assert!(s.reply(i, Err(ErrorCode::Locked)).is_ok());
    assert_eq!(
        s.reply(i, Err(ErrorCode::Locked)).unwrap_err(),
        ReplyError::NotPending
    );
}

// Lock state

#[test]
fn locked_vault_answers_locked_then_ready() {
    let (_, mut client, mut keyring, _) = paired();
    keyring.locked = true;
    let mut s = server();
    let trace = pump(&mut s, &mut client, &keyring, NOW, |c| c.hello().unwrap());
    assert_eq!(
        trace.client,
        vec![ClientEvent::Locked {
            app: "0.1.0".into(),
            ext: "1.0.4".into()
        }]
    );
    // Saying hello again while locked gets the same answer.
    let trace = pump(&mut s, &mut client, &keyring, NOW, |c| c.hello().unwrap());
    assert_eq!(trace.client.len(), 1);
    assert!(s.vault_locked().is_empty(), "already told");

    keyring.locked = false;
    let (_, events, _) = deliver(s.vault_opened(), &mut client);
    assert_eq!(events, vec![ClientEvent::Ready]);
    assert!(s.vault_opened().is_empty(), "ready only once");
    let trace = pump(&mut s, &mut client, &keyring, NOW, |c| c.hello().unwrap());
    assert_eq!(trace.client, vec![ClientEvent::Session]);
}

#[test]
fn locking_ends_the_session() {
    let (mut s, mut c, mut keyring, _) = session();
    let (i, frame) = c
        .request(&Request::Fill {
            id: "1".into(),
            url: "https://a.com/".into(),
        })
        .unwrap();
    s.on_frame(&frame, NOW, &keyring);

    keyring.locked = true;
    let (_, events, _) = deliver(s.vault_locked(), &mut c);
    assert_eq!(events, vec![ClientEvent::Push(Push::Locked)]);
    assert!(s.session_id().is_none());
    // The fill that was in flight can no longer be answered.
    let late = Reply::Fill {
        username: "u".into(),
        password: Secret::new("p"),
        otp: None,
    };
    assert_eq!(s.reply(i, Ok(late)).unwrap_err(), ReplyError::NoSession);
    assert!(s.push(&Push::Items).is_empty());

    let trace = pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    assert!(matches!(trace.client[..], [ClientEvent::Locked { .. }]));
    keyring.locked = false;
    deliver(s.vault_opened(), &mut c);
    let trace = pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    assert_eq!(trace.client, vec![ClientEvent::Session]);
}

#[test]
fn push_locked_is_vault_locked() {
    let (mut s, mut c, ..) = session();
    let (_, events, _) = deliver(s.push(&Push::Locked), &mut c);
    assert_eq!(events, vec![ClientEvent::Push(Push::Locked)]);
    assert!(s.session_id().is_none());
}

#[test]
fn locking_during_pairing_closes_the_prompt() {
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    let keyring = MemKeyring::default();
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    let out = s.vault_locked();
    assert!(matches!(out[..], [Output::PairingClosed, Output::Send(_)]));
    let (_, events, _) = deliver(out, &mut c);
    assert!(matches!(events[..], [ClientEvent::Locked { .. }]));
    assert!(s.answer(true, NOW).is_empty(), "the prompt is gone");
}

#[test]
fn locking_before_hello_says_nothing() {
    let mut s = server();
    assert!(s.vault_locked().is_empty());
    assert!(s.vault_opened().is_empty());
    let mut fresh = Server::new(common::config());
    assert!(fresh.vault_locked().is_empty());
}

#[test]
fn hello_while_locked_drops_a_pending_challenge() {
    let (mut keyring, _) = known_keyring();
    let mut s = server();
    s.on_frame(
        &ExtFrame::Hello {
            v: 1,
            ext: "1".into(),
            id: Some("known".into()),
            nonce: [0; 32],
        }
        .to_json(),
        NOW,
        &keyring,
    );
    keyring.locked = true;
    let out = s.on_frame(&ExtFrame::Proof { mac: [0; 32] }.to_json(), NOW, &keyring);
    assert!(matches!(
        app_frame(&sends(&out)[0]),
        AppFrame::Locked { .. }
    ));
    keyring.locked = false;
    assert!(closed_with(
        &s.on_frame(&ExtFrame::Proof { mac: [0; 32] }.to_json(), NOW, &keyring),
        CloseReason::Unexpected
    ));
}

#[test]
fn vault_locking_between_challenge_and_proof() {
    let (_, mut client, mut keyring, _) = paired();
    let mut s = server();
    let out = s.on_frame(&client.hello().unwrap(), NOW, &keyring);
    let (_, _, proof) = deliver(out, &mut client);
    keyring.locked = true;
    let out = s.on_frame(&proof[0], NOW, &keyring);
    assert!(s.session_id().is_none());
    let (_, events, _) = deliver(out, &mut client);
    assert!(matches!(events[..], [ClientEvent::Locked { .. }]));
    keyring.locked = false;
    deliver(s.vault_opened(), &mut client);
    let trace = pump(&mut s, &mut client, &keyring, NOW, |c| c.hello().unwrap());
    assert_eq!(trace.client, vec![ClientEvent::Session]);
}

#[test]
fn client_states() {
    let mut c = Client::new("1.0.4", None);
    assert_eq!(c.pair().unwrap_err(), ClientError::NotReady);
    assert_eq!(
        c.request(&Request::Status).unwrap_err(),
        ClientError::NotReady
    );
    c.hello().unwrap();
    assert_eq!(c.hello().unwrap_err(), ClientError::NotReady);
    assert_eq!(c.on_frame(b"nope"), Err(ClientError::Malformed));
    assert_eq!(
        c.on_frame(&AppFrame::Ready.to_json()),
        Err(ClientError::Closed)
    );
    let mut c = Client::new("1.0.4", None);
    assert_eq!(c.on_frame(&AppFrame::Offline.to_json()).unwrap().len(), 1);
}

#[test]
fn quit_reaches_the_extension_in_every_state() {
    let keyring = MemKeyring::default();
    let quits = |s: &mut Server, c: &mut Client| {
        let out = s.quit();
        assert!(closed_with(&out, CloseReason::Quit), "{out:?}");
        assert_eq!(app_frame(&sends(&out)[0]), AppFrame::Quit);
        let (_, events, replies) = deliver(out, c);
        assert_eq!(events, vec![ClientEvent::Quit]);
        assert!(replies.is_empty());
        assert!(s.is_closed());
        assert!(s.quit().is_empty(), "once closed, nothing more");
    };
    // Before the host header, before hello, unpaired, during a pairing prompt, in session.
    quits(
        &mut Server::new(common::config()),
        &mut Client::new("1.0.4", None),
    );
    quits(&mut server(), &mut Client::new("1.0.4", None));
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    quits(&mut s, &mut c);
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    pump(&mut s, &mut c, &keyring, NOW, |c| c.hello().unwrap());
    pump(&mut s, &mut c, &keyring, NOW, |c| c.pair().unwrap());
    let out = s.quit();
    assert!(
        matches!(
            out[..],
            [
                Output::Send(_),
                Output::PairingClosed,
                Output::Close(CloseReason::Quit)
            ]
        ),
        "the prompt goes too: {out:?}"
    );
    let (mut s, mut c, _, _) = session();
    quits(&mut s, &mut c);
    // While locked as well.
    let locked = MemKeyring {
        locked: true,
        ..Default::default()
    };
    let mut s = server();
    let mut c = Client::new("1.0.4", None);
    pump(&mut s, &mut c, &locked, NOW, |c| c.hello().unwrap());
    quits(&mut s, &mut c);
}
