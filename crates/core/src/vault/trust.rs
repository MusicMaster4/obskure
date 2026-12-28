//! A local, fixed-term alternative to the password and code. Never part of a backup.
use super::Vault;
use crate::{clock::DAY, crypto, env::Env, format::Header, keys::VaultKey, Error, Result};
use zeroize::Zeroizing;

const TERM: u64 = 30 * DAY;

fn wrapping_key(env: &Env, header: &Header) -> Result<Zeroizing<[u8; 32]>> {
    let slot = header.device_slot();
    if env.device().id() != slot.id {
        return Err(Error::NeedsRecovery);
    }
    let secret = env
        .device()
        .unseal(slot.sealed)
        .map_err(|_| Error::Device)?;
    let mut key = Zeroizing::new([0; 32]);
    crypto::hkdf_sha256(
        secret.expose(),
        &header.vault_id.0,
        b"obskure/v1/trusted-pc",
        key.as_mut(),
    )?;
    Ok(key)
}

impl Vault {
    /// The session calls this only on successful two-step sign-in.
    pub fn remember(&self) -> Result<(Vec<u8>, u64)> {
        self.usable()?;
        let key = wrapping_key(&self.core.env, &self.core.header)?;
        let now = self.core.env.now();
        let nonce = crypto::random_array()?;
        let mut ticket = now.to_le_bytes().to_vec();
        ticket.extend(nonce);
        ticket.extend(crypto::seal(
            &key,
            &nonce,
            &now.to_le_bytes(),
            self.core.vk.expose(),
        )?);
        Ok((ticket, now.saturating_add(TERM)))
    }
}

pub(super) fn open(env: &Env, header: &Header, ticket: &[u8]) -> Result<(VaultKey, u64)> {
    if ticket.len() != 8 + crypto::NONCE_LEN + 32 + crypto::TAG_LEN {
        return Err(Error::Corrupt);
    }
    let (issued, rest) = ticket.split_at(8);
    let (nonce, ciphertext) = rest.split_at(crypto::NONCE_LEN);
    let start = u64::from_le_bytes(issued.try_into().map_err(|_| Error::Corrupt)?);
    let expires = start.saturating_add(TERM);
    if !(start..expires).contains(&env.now()) {
        return Err(Error::Expired);
    }
    let key = wrapping_key(env, header)?;
    let vk = crypto::open(
        &key,
        nonce.try_into().map_err(|_| Error::Corrupt)?,
        issued,
        ciphertext,
    )
    .ok_or(Error::Corrupt)?;
    Ok((
        VaultKey::from_bytes(vk.as_slice().try_into().map_err(|_| Error::Corrupt)?),
        expires,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{
        tests::{Fixture, PW, PW2},
        LockedVault,
    };
    #[test]
    fn bound_to_time_device_vault_and_key() {
        let (f, mut v) = Fixture::new();
        let (ticket, end) = v.remember().unwrap();
        let mut changed = ticket.clone();
        changed[0] ^= 1;
        assert!(f.locked().resume(&changed).is_err());
        assert!(LockedVault::open(&f.other_computer(), &f.path)
            .unwrap()
            .resume(&ticket)
            .is_err());
        let (mut resumed, until) = f.locked().resume(&ticket).unwrap();
        assert_eq!(end, until);
        assert_eq!(resumed.authorize(), Err(Error::CodeRequired));
        v.change_master(PW, PW2, &f.next_code()).unwrap();
        assert!(f.locked().resume(&ticket).is_err());
        let (ticket, _) = v.remember().unwrap();
        f.clock.advance(TERM);
        assert_eq!(f.locked().resume(&ticket).unwrap_err(), Error::Expired);
    }
}
