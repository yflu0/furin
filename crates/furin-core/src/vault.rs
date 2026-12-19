//! Authenticated storage for private job configuration, separate from SQLite and its WAL.
use anyhow::{anyhow, ensure, Result};
use ring::{
    aead::{Aad, LessSafeKey, Nonce, UnboundKey, CHACHA20_POLY1305},
    rand::{SecureRandom, SystemRandom},
};
use std::{
    fs,
    io::{ErrorKind, Write},
    os::unix::fs::MetadataExt,
    path::Path,
};

pub(crate) struct Vault(LessSafeKey);
impl Vault {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("specs.key");
        if let Err(e) = fs::symlink_metadata(&path) {
            if e.kind() != ErrorKind::NotFound {
                return Err(e.into());
            }
            let mut bytes = [0; 32];
            SystemRandom::new()
                .fill(&mut bytes)
                .map_err(|_| anyhow!("randomness unavailable"))?;
            let mut f = tempfile::NamedTempFile::new_in(root)?;
            f.write_all(&bytes)?;
            f.as_file().sync_all()?;
            f.persist_noclobber(&path)?;
            fs::File::open(root)?.sync_all()?;
        }
        let meta = fs::symlink_metadata(&path)?;
        ensure!(
            meta.is_file() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
            "invalid job key permissions"
        );
        let key = UnboundKey::new(&CHACHA20_POLY1305, &fs::read(path)?)
            .map_err(|_| anyhow!("invalid job key"))?;
        Ok(Self(LessSafeKey::new(key)))
    }
    pub fn seal(&self, id: &str, mut data: Vec<u8>) -> Result<Vec<u8>> {
        let mut nonce = [0; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| anyhow!("randomness unavailable"))?;
        self.0
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(id.as_bytes()),
                &mut data,
            )
            .map_err(|_| anyhow!("job encryption failed"))?;
        let mut out = nonce.to_vec();
        out.extend(data);
        Ok(out)
    }
    pub fn read<T: serde::de::DeserializeOwned>(&self, id: &str, data: &mut [u8]) -> Result<T> {
        ensure!(data.len() >= 12, "invalid job configuration");
        let (nonce, cipher) = data.split_at_mut(12);
        let plain = self
            .0
            .open_in_place(
                Nonce::try_assume_unique_for_key(nonce).unwrap(),
                Aad::from(id.as_bytes()),
                cipher,
            )
            .map_err(|_| anyhow!("job configuration authentication failed"))?;
        Ok(serde_json::from_slice(plain)?)
    }
}
