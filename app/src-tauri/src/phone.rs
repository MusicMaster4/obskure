//! One paired phone. Only listen on the IPv4 address reported by the installed Tailscale CLI.
//! Never accept an address, port, path or executable from the WebView.
use crate::{
    error::{ApiError, ApiResult, Code},
    session::Session,
    updater::{UpdateStatus, Updater},
};
use hmac::{Hmac, KeyInit, Mac};
use obskure_core::{PhoneLink, RecoveryGroups};
use sha2::Sha256;
use std::{
    fs,
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard, OnceLock, Weak},
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 45893;
const POLL: u8 = 1;
const SYNC: u8 = 2;
const LOCK: u8 = 3;
const ACK: u8 = 4;
const VERSION: u8 = 5;
const RELEASE: u8 = 4;
const OK: u8 = 0;
const LOCK_PHONE: u8 = 1;
const COPY: u8 = 2;
const UNAVAILABLE: u8 = 3;

fn tailnet(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

pub(crate) fn address() -> Option<Ipv4Addr> {
    let output = Command::new(r"C:\Program Files\Tailscale\tailscale.exe")
        .args(["ip", "-4"])
        .creation_flags(0x08000000)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|ip| tailnet(*ip))
}

#[derive(Default)]
struct State {
    link: Option<Arc<PhoneLink>>,
    pending: Option<[u8; 16]>,
}

pub(crate) struct Phone {
    path: PathBuf,
    state: Mutex<State>,
    updater: OnceLock<Weak<Updater>>,
}

impl Phone {
    pub(crate) fn new(vault: &Path) -> Self {
        Self {
            path: vault.with_extension("link"),
            state: Mutex::default(),
            updater: OnceLock::new(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn status(&self) -> (bool, bool) {
        let g = self.state();
        (g.link.is_some(), g.pending.is_some())
    }

    fn queue(&self) {
        let mut g = self.state();
        if g.link.is_none() {
            return;
        }
        let mut token = [0; 16];
        if getrandom::fill(&mut token).is_ok() {
            g.pending = Some(token);
            let _ = fs::write(self.path.with_extension("pending"), token);
        }
    }

    pub(crate) fn forget(&self) -> ApiResult<()> {
        let mut g = self.state();
        if let Err(e) = fs::remove_file(&self.path) {
            if e.kind() != io::ErrorKind::NotFound {
                return Err(ApiError::IO);
            }
        }
        let _ = fs::remove_file(self.path.with_extension("pending"));
        *g = State::default();
        Ok(())
    }
}

impl Session {
    pub fn lock_now(&self) {
        self.phone.queue();
        self.lock();
    }

    pub(crate) fn link_phone(
        &self,
        password: &str,
        code: &str,
    ) -> ApiResult<(Ipv4Addr, RecoveryGroups)> {
        let ip = address().ok_or(ApiError::App(Code::Offline))?;
        let result = self.with_vault_out(|v| {
            let (link, groups) = v.link_phone(&self.phone.path, password, code)?;
            let mut g = self.phone.state();
            let _ = fs::remove_file(self.phone.path.with_extension("pending"));
            *g = State {
                link: Some(Arc::new(link)),
                pending: None,
            };
            Ok((ip, groups))
        });
        self.publish();
        result
    }

    fn phone_reply(&self, link: &Arc<PhoneLink>, op: u8, token: &[u8]) -> Option<Vec<u8>> {
        {
            let mut g = self.phone.state();
            if !Arc::ptr_eq(g.link.as_ref()?, link) {
                return None;
            }
            if op == ACK && g.pending.as_ref().is_some_and(|t| t == token) {
                g.pending = None;
                let _ = fs::remove_file(self.phone.path.with_extension("pending"));
            }
            if op != LOCK {
                if let Some(pending) = g.pending {
                    let mut response = vec![LOCK_PHONE];
                    response.extend(pending);
                    return Some(response);
                }
            }
        }
        match op {
            LOCK => self.lock(),
            SYNC => {
                let Ok(copy) = self.with_vault(|v, _| Ok(v.phone_copy(link)?)) else {
                    return Some(vec![UNAVAILABLE]);
                };
                if !Arc::ptr_eq(self.phone.state().link.as_ref()?, link) {
                    return None;
                }
                let mut response = vec![COPY];
                response.extend(copy);
                return Some(response);
            }
            VERSION => {
                // Only an offer from the signed Windows update check or the installed build.
                let status = self
                    .phone
                    .updater
                    .get()
                    .and_then(Weak::upgrade)
                    .map(|u| u.status());
                let version = match status {
                    Some(UpdateStatus::Available { version, .. }) => version,
                    _ => self.state().version,
                };
                let mut response = vec![RELEASE];
                response.extend(version.as_bytes());
                return Some(response);
            }
            POLL | ACK => (),
            _ => return None,
        }
        Some(vec![OK])
    }
}

fn mac(link: &PhoneLink, parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(link.key()).expect("HMAC accepts any key");
    for part in parts {
        mac.update(part);
    }
    mac
}

fn exchange(session: &Session, stream: &mut TcpStream) -> io::Result<()> {
    let Some(link) = session.phone.state().link.clone() else {
        return Ok(());
    };
    let timeout = Some(Duration::from_secs(3));
    stream.set_read_timeout(timeout)?;
    stream.set_write_timeout(timeout)?;
    let mut challenge = [0; 32];
    getrandom::fill(&mut challenge).map_err(|_| io::ErrorKind::Other)?;
    stream.write_all(&challenge)?;
    let mut request = [0; 49];
    stream.read_exact(&mut request)?;
    let (body, tag) = request.split_at(17);
    if mac(&link, &[b"request", &challenge, body])
        .verify_slice(tag)
        .is_err()
    {
        return Ok(());
    }
    let Some(reply) = session.phone_reply(&link, body[0], &body[1..]) else {
        return Ok(());
    };
    let proof = mac(&link, &[b"response", &challenge, body, &reply])
        .finalize()
        .into_bytes();
    stream.write_all(&(reply.len() as u32).to_be_bytes())?;
    stream.write_all(&reply)?;
    stream.write_all(&proof)
}

pub(crate) fn start(session: &Arc<Session>, updater: &Arc<Updater>) -> io::Result<()> {
    let _ = session.phone.updater.set(Arc::downgrade(updater));
    let weak = Arc::downgrade(session);
    thread::Builder::new()
        .name("obskure-phone".into())
        .spawn(move || {
            let mut listener: Option<(Ipv4Addr, TcpListener)> = None;
            let mut refresh = Instant::now();
            loop {
                let Some(session) = weak.upgrade() else { break };
                let phone = &session.phone;
                if !phone.status().0 && phone.path.is_file() {
                    if let Ok(link) = PhoneLink::load(session.env(), &phone.path) {
                        let mut g = phone.state();
                        if g.link.is_none() && phone.path.is_file() {
                            g.pending = fs::File::open(phone.path.with_extension("pending"))
                                .ok()
                                .and_then(|mut file| {
                                    let mut token = [0; 16];
                                    file.read_exact(&mut token).ok().map(|_| token)
                                });
                            g.link = Some(Arc::new(link));
                        }
                    }
                }
                if !phone.status().0 {
                    listener = None;
                    refresh = Instant::now();
                    thread::sleep(Duration::from_millis(500));
                    continue;
                }
                if Instant::now() >= refresh {
                    let ip = address();
                    if listener.as_ref().map(|l| l.0) != ip {
                        listener = ip.and_then(|ip| {
                            let socket = TcpListener::bind((ip, PORT)).ok()?;
                            socket.set_nonblocking(true).ok()?;
                            Some((ip, socket))
                        });
                    }
                    refresh = Instant::now()
                        + Duration::from_secs(if listener.is_some() { 60 } else { 5 });
                }
                if let Some((_, socket)) = &listener {
                    if let Ok((mut stream, peer)) = socket.accept() {
                        if matches!(peer.ip(), std::net::IpAddr::V4(ip) if tailnet(ip))
                            && stream.set_nonblocking(false).is_ok()
                        {
                            let _ = exchange(&session, &mut stream);
                        }
                    }
                }
                thread::sleep(Duration::from_millis(80));
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "test-support")]
    #[test]
    fn linked_phone_syncs_and_both_directions_lock() {
        use crate::session::tests::{next_code, onboard, rig, PASSWORD};
        let r = rig("phone");
        let (totp, _) = onboard(&r);
        let s = &r.session;
        let link = s
            .with_vault_out(|v| {
                Ok(
                    v.link_phone(&s.phone.path, PASSWORD, &next_code(&r, &totp))?
                        .0,
                )
            })
            .unwrap();
        let link = Arc::new(link);
        s.phone.state().link = Some(link.clone());
        assert_eq!(s.phone_reply(&link, SYNC, &[]).unwrap()[0], COPY);
        s.lock_now();
        let pending = s.phone_reply(&link, POLL, &[]).unwrap();
        assert_eq!(pending[0], LOCK_PHONE);
        assert_eq!(s.phone_reply(&link, ACK, &[]), Some(pending.clone()));
        assert_eq!(s.phone_reply(&link, ACK, &pending[1..]), Some(vec![OK]));
        assert!(!s.phone.status().1);
        assert_eq!(s.phone_reply(&link, SYNC, &[]), Some(vec![UNAVAILABLE]));
        s.unlock(PASSWORD).unwrap();
        s.sign_in(&next_code(&r, &totp), true).unwrap();
        assert!(s.is_unlocked());
        assert_eq!(s.phone_reply(&link, LOCK, &[]), Some(vec![OK]));
        s.resume_when_active(|| true);
        assert!(!s.is_unlocked());
        s.phone.forget().unwrap();
        assert_eq!(s.phone_reply(&link, POLL, &[]), None);
    }

    #[test]
    fn rejects_lan_loopback_and_public_addresses() {
        for (ip, allowed) in [
            ("100.63.255.255", false),
            ("100.64.0.1", true),
            ("100.127.255.254", true),
            ("100.128.0.1", false),
            ("127.0.0.1", false),
            ("192.168.1.1", false),
        ] {
            assert_eq!(tailnet(ip.parse().unwrap()), allowed);
        }
    }
}
