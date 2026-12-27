//! Checks `tests/vectors.json`, the fixed values the TypeScript extension is tested against.
//!
//! Regenerate after a deliberate protocol change with `OBSKURE_BLESS_VECTORS=1 cargo test
//! -p obskure-bridge --test vectors`, then review the diff.

mod common;

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use common::{config, header, FixedEntropy, MemKeyring};
use obskure_bridge::client::{Client, ClientEvent};
use obskure_bridge::crypto::{
    challenge_mac, commitment, gcm_nonce, open, pair_key_from_shared, pairing_code, proof_mac,
    seal, session_keys, transcript, EphemeralKey, Nonce,
};
use obskure_bridge::ops::{Reply, Request};
use obskure_bridge::server::{Output, Server};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

fn b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

fn b64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn run(start: u8) -> Nonce {
    std::array::from_fn(|i| start + i as u8)
}

fn jwk(secret: &[u8; 32], public: &[u8; 65]) -> Value {
    json!({"kty": "EC", "crv": "P-256", "x": b64url(&public[1..33]), "y": b64url(&public[33..]), "d": b64url(secret)})
}

const E2A_PLAIN: &str = r#"{"i":1,"op":"status"}"#;
const A2E_PLAIN: &str =
    r#"{"i":1,"ok":true,"version":"0.1.0","ext":"1.0.4","count":3,"autofill":true}"#;

fn generate() -> Value {
    let ext_secret: [u8; 32] = Sha256::digest(b"obskure test vector: extension key").into();
    let app_secret: [u8; 32] = Sha256::digest(b"obskure test vector: app key").into();
    let hello_nonce_unpaired = run(0x00);
    let pair_nonce_ext = run(0x20);
    let pair_nonce_app = run(0x40);
    let hello_nonce = run(0x60);
    let challenge_nonce = run(0x80);
    let id_bytes: [u8; 16] = std::array::from_fn(|i| 0xa0 + i as u8);

    let ext_key = EphemeralKey::from_secret_bytes(&ext_secret).expect("valid scalar");
    let app_key = EphemeralKey::from_secret_bytes(&app_secret).expect("valid scalar");
    let commit = commitment(ext_key.public(), &pair_nonce_ext);
    let t = transcript(
        ext_key.public(),
        &pair_nonce_ext,
        app_key.public(),
        &pair_nonce_app,
    );
    let shared = ext_key.shared_secret(app_key.public()).unwrap();
    assert_eq!(*shared, *app_key.shared_secret(ext_key.public()).unwrap());
    let k = pair_key_from_shared(&shared, &t);
    let code = pairing_code(&t);
    let challenge = challenge_mac(&k, &hello_nonce, &challenge_nonce);
    let proof = proof_mac(&k, &hello_nonce, &challenge_nonce);
    let keys = session_keys(&k, &hello_nonce, &challenge_nonce);
    let e2a_d = seal(&keys.e2a, 0, E2A_PLAIN.as_bytes());
    let a2e_d = seal(&keys.a2e, 0, A2E_PLAIN.as_bytes());
    assert_eq!(
        &open(&keys.e2a, 0, &e2a_d).unwrap()[..],
        E2A_PLAIN.as_bytes()
    );
    assert!(open(&keys.e2a, 1, &e2a_d).is_none());

    // The same run through both state machines must produce exactly these values.
    let mut server = Server::with_entropy(
        config(),
        FixedEntropy::boxed(vec![
            app_secret.to_vec(),
            pair_nonce_app.to_vec(),
            id_bytes.to_vec(),
            challenge_nonce.to_vec(),
        ]),
    );
    let mut client = Client::with_entropy(
        "1.0.4",
        None,
        FixedEntropy::boxed(vec![
            hello_nonce_unpaired.to_vec(),
            ext_secret.to_vec(),
            pair_nonce_ext.to_vec(),
            hello_nonce.to_vec(),
        ]),
    );
    let mut keyring = MemKeyring::default();
    let mut frames: Vec<Value> = vec![json!({"from": "host", "frame": common::json(&header())})];
    let mut log =
        |from: &str, bytes: &[u8]| frames.push(json!({"from": from, "frame": common::json(bytes)}));

    assert!(server.on_frame(&header(), 0, &keyring).is_empty());
    let ext_says = |server: &mut Server,
                    keyring: &MemKeyring,
                    bytes: Vec<u8>,
                    log: &mut dyn FnMut(&str, &[u8])| {
        log("ext", &bytes);
        let out = server.on_frame(&bytes, 0, keyring);
        for o in &out {
            if let Output::Send(b) = o {
                log("app", b);
            }
        }
        out
    };

    let out = ext_says(&mut server, &keyring, client.hello().unwrap(), &mut log);
    common::deliver(out, &mut client);
    let out = ext_says(&mut server, &keyring, client.pair().unwrap(), &mut log);
    let (_, events, replies) = common::deliver(out, &mut client);
    assert_eq!(events, vec![ClientEvent::Code(code.clone())]);
    let out = ext_says(&mut server, &keyring, replies[0].clone(), &mut log);
    let Output::Pairing(prompt) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(prompt.code, code);

    let out = server.answer(true, 0);
    let Output::Paired(paired) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!(paired.key.expose(), k.expose());
    keyring.keys.insert(paired.id.clone(), paired.key.clone());
    for o in &out {
        if let Output::Send(b) = o {
            log("app", b);
        }
    }
    common::deliver(out, &mut client);
    assert_eq!(client.pairing().unwrap().key.expose(), k.expose());

    let out = ext_says(&mut server, &keyring, client.hello().unwrap(), &mut log);
    let (_, _, replies) = common::deliver(out, &mut client);
    let out = ext_says(&mut server, &keyring, replies[0].clone(), &mut log);
    let (_, events, _) = common::deliver(out, &mut client);
    assert_eq!(events, vec![ClientEvent::Session]);

    let (i, request) = client.request(&Request::Status).unwrap();
    let out = ext_says(&mut server, &keyring, request, &mut log);
    let Output::Request(incoming) = &out[0] else {
        panic!("{out:?}")
    };
    assert_eq!((incoming.i(), incoming.request()), (i, &Request::Status));
    let reply = Reply::Status {
        version: "0.1.0".into(),
        ext: "1.0.4".into(),
        count: 3,
        autofill: true,
    };
    let out = server.reply(i, Ok(reply.clone())).unwrap();
    for o in &out {
        if let Output::Send(b) = o {
            log("app", b);
        }
    }
    let (_, events, _) = common::deliver(out, &mut client);
    assert_eq!(
        events,
        vec![ClientEvent::Reply {
            i,
            result: Ok(reply)
        }]
    );

    let id = hex(&id_bytes);
    json!({
        "about": "Fixed inputs and every derived value of protocol v1. Generated by crates/bridge/tests/vectors.rs.",
        "conventions": {
            "binary": "standard base64 alphabet with = padding",
            "nonces": "32 bytes",
            "public_keys": "P-256, uncompressed SEC1, 65 bytes starting with 0x04",
            "commit": "SHA-256(pubE || nonceE), nonceE being pair_nonce_ext, not the hello nonce",
            "T": "SHA-256(utf8('obskure pair v1') || pubE || nonceE || pubA || nonceA)",
            "ecdh": "x coordinate of the shared point, 32 bytes (WebCrypto deriveBits length 256)",
            "K": "HKDF-SHA256(ikm = ecdh, salt = T, info = utf8('obskure/v1/pair')), 32 bytes",
            "code": "u32 big endian of T[0..4] mod 1000000, zero padded, as 'ddd ddd'",
            "challenge_mac": "HMAC-SHA256(K, utf8('app') || hello_nonce || challenge_nonce)",
            "proof_mac": "HMAC-SHA256(K, utf8('ext') || hello_nonce || challenge_nonce)",
            "session_keys": "HKDF-SHA256(ikm = K, salt = hello_nonce || challenge_nonce, info = utf8('obskure/v1/e2a') or utf8('obskure/v1/a2e')), 32 bytes each",
            "d": "AES-256-GCM(key, iv = 4 zero bytes || u64 big endian counter, no additional data): ciphertext then 16-byte tag",
            "counters": "start at 0 in each direction, +1 per message, never sent"
        },
        "ext": {
            "secret": b64(&ext_secret),
            "jwk": jwk(&ext_secret, ext_key.public()),
            "pub": b64(ext_key.public()),
            "hello_nonce_unpaired": b64(&hello_nonce_unpaired),
            "pair_nonce": b64(&pair_nonce_ext),
            "hello_nonce": b64(&hello_nonce)
        },
        "app": {
            "secret": b64(&app_secret),
            "jwk": jwk(&app_secret, app_key.public()),
            "pub": b64(app_key.public()),
            "pair_nonce": b64(&pair_nonce_app),
            "challenge_nonce": b64(&challenge_nonce)
        },
        "commit": b64(&commit),
        "T": b64(&t),
        "ecdh": b64(&shared[..]),
        "K": b64(k.expose()),
        "code": code,
        "id": id,
        "challenge_mac": b64(&challenge),
        "proof_mac": b64(&proof),
        "key_e2a": b64(keys.e2a.expose()),
        "key_a2e": b64(keys.a2e.expose()),
        "messages": [
            {"dir": "e2a", "counter": 0, "iv": b64(&gcm_nonce(0)), "plain": E2A_PLAIN, "d": b64(&e2a_d)},
            {"dir": "a2e", "counter": 0, "iv": b64(&gcm_nonce(0)), "plain": A2E_PLAIN, "d": b64(&a2e_d)}
        ],
        "frames": frames
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("vectors.json")
}

#[test]
fn vectors_match() {
    let generated = generate();
    if std::env::var_os("OBSKURE_BLESS_VECTORS").is_some() {
        let mut text = serde_json::to_string_pretty(&generated).unwrap();
        text.push('\n');
        std::fs::write(path(), text).unwrap();
    }
    let on_disk: Value =
        serde_json::from_str(&std::fs::read_to_string(path()).expect("vectors.json exists"))
            .unwrap();
    assert_eq!(generated, on_disk);
}

/// The file on its own, without trusting `generate`: each message decrypts under the
/// recorded key, and the session frames carry exactly the recorded `d`.
#[test]
fn file_is_self_consistent() {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path()).unwrap()).unwrap();
    let bytes = |p: &str| {
        STANDARD
            .decode(v.pointer(p).unwrap().as_str().unwrap())
            .unwrap()
    };
    let k = obskure_bridge::crypto::PairKey::from_slice(&bytes("/K")).unwrap();
    let hello: Nonce = bytes("/ext/hello_nonce").try_into().unwrap();
    let challenge: Nonce = bytes("/app/challenge_nonce").try_into().unwrap();
    let keys = session_keys(&k, &hello, &challenge);
    assert_eq!(keys.e2a.expose()[..], bytes("/key_e2a")[..]);
    assert_eq!(keys.a2e.expose()[..], bytes("/key_a2e")[..]);
    for (n, key) in [(0, &keys.e2a), (1, &keys.a2e)] {
        let d = bytes(&format!("/messages/{n}/d"));
        let plain = v
            .pointer(&format!("/messages/{n}/plain"))
            .unwrap()
            .as_str()
            .unwrap();
        assert_eq!(&open(key, 0, &d).unwrap()[..], plain.as_bytes());
    }
    let frames = v["frames"].as_array().unwrap();
    let m: Vec<&Value> = frames.iter().filter(|f| f["frame"]["t"] == "m").collect();
    assert_eq!(m[0]["frame"]["d"], v["messages"][0]["d"]);
    assert_eq!(m[1]["frame"]["d"], v["messages"][1]["d"]);
    let t = frames
        .iter()
        .map(|f| f["frame"]["t"].as_str().unwrap_or("header"))
        .collect::<Vec<_>>();
    assert_eq!(
        t,
        [
            "header",
            "hello",
            "unpaired",
            "pair",
            "pair_key",
            "pair_open",
            "paired",
            "hello",
            "challenge",
            "proof",
            "session",
            "m",
            "m"
        ]
    );
}
