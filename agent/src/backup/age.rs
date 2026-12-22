//! Encrypted archives in the age v1 format (https://age-encryption.org/v1) with a passphrase, so
//! a backup can be opened without Nexus: `age -d -o backup.tar.gz backup.tar.gz.age`.
//!
//! The passphrase goes through scrypt; the data is ChaCha20-Poly1305 in 64 KiB chunks, each
//! checked on its own, with the last one marked so a cut-off file is noticed.

use std::{
    fs::File,
    io::{self, BufRead, BufReader, BufWriter, Read, Write},
    path::Path,
};

use anyhow::{Context, bail};
use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD as B64};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

const VERSION: &str = "age-encryption.org/v1";
const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
/// scrypt cost: 2^16 needs 64 MB for a moment, which a small Pi still has.
const LOG_N: u8 = if cfg!(test) { 8 } else { 16 };
/// Refuse files that ask for more (a prepared file could otherwise eat the machine's memory).
const MAX_LOG_N: u8 = 18;

fn hmac(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("any key length works");
    for p in parts {
        m.update(p);
    }
    m
}

/// HKDF-SHA256 with one block of output.
fn hkdf(key: &[u8], salt: &[u8], info: &str) -> [u8; 32] {
    let prk = hmac(salt, &[key]).finalize().into_bytes();
    hmac(&prk, &[info.as_bytes(), &[1]]).finalize().into_bytes().into()
}

fn cipher(key: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("32-byte key"))
}

fn wrap_key(passphrase: &str, salt: &[u8], log_n: u8) -> anyhow::Result<LessSafeKey> {
    let salt = [VERSION.as_bytes(), b"/scrypt", salt].concat();
    let params = scrypt::Params::new(log_n, 8, 1).context("bad scrypt parameters")?;
    let mut key = [0u8; 32];
    scrypt::scrypt(passphrase.as_bytes(), &salt, &params, &mut key).context("scrypt failed")?;
    Ok(cipher(&key))
}

/// The chunk cipher: an 11-byte counter and a "last chunk" byte make the nonce.
pub struct Stream {
    key: LessSafeKey,
    counter: u64,
}

impl Stream {
    fn new(file_key: &[u8], nonce: &[u8]) -> Self {
        Self {
            key: cipher(&hkdf(file_key, nonce, "payload")),
            counter: 0,
        }
    }

    fn nonce(&mut self, last: bool) -> Nonce {
        let mut n = [0u8; 12];
        n[3..11].copy_from_slice(&self.counter.to_be_bytes());
        n[11] = u8::from(last);
        self.counter += 1;
        Nonce::assume_unique_for_key(n)
    }

    fn seal(&mut self, chunk: &mut Vec<u8>, last: bool) -> io::Result<()> {
        let n = self.nonce(last);
        self.key
            .seal_in_place_append_tag(n, Aad::empty(), chunk)
            .map_err(|_| io::Error::other("encryption failed"))
    }

    fn open<'a>(&mut self, chunk: &'a mut [u8], last: bool) -> anyhow::Result<&'a [u8]> {
        let n = self.nonce(last);
        match self.key.open_in_place(n, Aad::empty(), chunk) {
            Ok(plain) => Ok(plain),
            Err(_) => bail!("the encrypted archive is damaged, cut off or was changed"),
        }
    }
}

/// Where an archive is written: the file as it is, or encrypted on the way there.
pub enum Sink {
    Plain(File),
    Age { out: File, stream: Stream, buf: Vec<u8> },
}

impl Sink {
    /// Writes readable archives without a passphrase. Slow with one (scrypt): call it off the
    /// async threads.
    pub fn new(mut out: File, passphrase: &str) -> anyhow::Result<Self> {
        if passphrase.is_empty() {
            return Ok(Sink::Plain(out));
        }
        let (mut file_key, mut salt, mut nonce) = ([0u8; 16], [0u8; 16], [0u8; 16]);
        for b in [&mut file_key, &mut salt, &mut nonce] {
            aws_lc_rs::rand::fill(b).ok().context("no random numbers")?;
        }
        let mut body = file_key.to_vec();
        wrap_key(passphrase, &salt, LOG_N)?
            .seal_in_place_append_tag(Nonce::assume_unique_for_key([0; 12]), Aad::empty(), &mut body)
            .ok()
            .context("encryption failed")?;
        let head = format!(
            "{VERSION}\n-> scrypt {} {LOG_N}\n{}\n---",
            B64.encode(salt),
            B64.encode(body)
        );
        let mac = hmac(&hkdf(&file_key, &[], "header"), &[head.as_bytes()]);
        writeln!(out, "{head} {}", B64.encode(mac.finalize().into_bytes()))?;
        out.write_all(&nonce)?;
        Ok(Sink::Age {
            out,
            stream: Stream::new(&file_key, &nonce),
            buf: Vec::with_capacity(CHUNK + TAG),
        })
    }

    /// Writes the last chunk. An archive without it is refused when it is opened.
    pub fn finish(self) -> io::Result<File> {
        match self {
            Sink::Plain(f) => Ok(f),
            Sink::Age {
                mut out,
                mut stream,
                mut buf,
            } => {
                stream.seal(&mut buf, true)?;
                out.write_all(&buf)?;
                Ok(out)
            }
        }
    }
}

impl Write for Sink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Sink::Plain(f) => f.write(data),
            Sink::Age { out, stream, buf } => {
                // A full chunk waits until more data comes: only then is it not the last one.
                if buf.len() == CHUNK && !data.is_empty() {
                    stream.seal(buf, false)?;
                    out.write_all(buf)?;
                    buf.clear();
                }
                let n = data.len().min(CHUNK - buf.len());
                buf.extend_from_slice(&data[..n]);
                Ok(n)
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Sink::Plain(f) => f.flush(),
            Sink::Age { out, .. } => out.flush(),
        }
    }
}

fn line(r: &mut impl BufRead) -> anyhow::Result<String> {
    let mut s = String::new();
    r.by_ref().take(256).read_line(&mut s)?;
    if s.pop() != Some('\n') {
        bail!("this is not an archive encrypted with a passphrase");
    }
    Ok(s)
}

/// Decrypts `from` into the new private file `to`. Leaves an incomplete `to` behind on errors.
pub fn decrypt_file(from: &Path, to: &Path, passphrase: &str) -> anyhow::Result<()> {
    if passphrase.is_empty() {
        bail!("this archive is encrypted: enter its passphrase");
    }
    let mut r = BufReader::with_capacity(CHUNK, File::open(from)?);
    let (version, stanza, body, mac) = (line(&mut r)?, line(&mut r)?, line(&mut r)?, line(&mut r)?);
    let parts: Vec<&str> = stanza.split(' ').collect();
    let (["->", "scrypt", salt, log_n], Some(tag)) = (parts.as_slice(), mac.strip_prefix("--- ")) else {
        bail!("this archive was not encrypted with a passphrase");
    };
    if version != VERSION {
        bail!("unknown encryption format");
    }
    let log_n: u8 = log_n.parse().context("bad scrypt cost")?;
    if !(1..=MAX_LOG_N).contains(&log_n) {
        bail!("the archive asks for too much memory to open");
    }
    let (salt, mut wrapped, tag) = (B64.decode(salt)?, B64.decode(&body)?, B64.decode(tag)?);
    if salt.len() != 16 || wrapped.len() != 32 {
        bail!("the archive's encryption header is damaged");
    }
    let key = wrap_key(passphrase, &salt, log_n)?;
    let zero = Nonce::assume_unique_for_key([0; 12]);
    let Ok(file_key) = key.open_in_place(zero, Aad::empty(), &mut wrapped) else {
        bail!("wrong passphrase for this archive");
    };
    let head = format!("{version}\n{stanza}\n{body}\n---");
    if hmac(&hkdf(file_key, &[], "header"), &[head.as_bytes()])
        .verify_slice(&tag)
        .is_err()
    {
        bail!("the archive's encryption header was changed");
    }
    let mut nonce = [0u8; 16];
    r.read_exact(&mut nonce).context("the encrypted archive is cut off")?;
    let mut stream = Stream::new(file_key, &nonce);

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = BufWriter::new(options.open(to)?);
    let mut buf = Vec::with_capacity(CHUNK + TAG);
    loop {
        buf.clear();
        r.by_ref().take((CHUNK + TAG) as u64).read_to_end(&mut buf)?;
        let last = r.fill_buf()?.is_empty();
        out.write_all(stream.open(&mut buf, last)?)?;
        if last {
            break;
        }
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const PASS: &str = "correct horse battery";

    fn seal(path: &Path, data: &[u8]) {
        let mut s = Sink::new(File::create(path).unwrap(), PASS).unwrap();
        s.write_all(data).unwrap();
        s.finish().unwrap();
    }

    #[test]
    fn round_trip_and_every_kind_of_damage_is_refused() {
        let dir = std::env::temp_dir().join(format!("nexus-age-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let (a, b) = (dir.join("a.age"), dir.join("b"));
        let open = |pass: &str| {
            let _ = fs::remove_file(&b);
            decrypt_file(&a, &b, pass).map(|()| fs::read(&b).unwrap())
        };
        for len in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK] {
            let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            seal(&a, &data);
            assert_eq!(open(PASS).unwrap(), data, "{len} bytes");
        }
        let good = fs::read(&a).unwrap();
        assert!(
            open("another passphrase")
                .unwrap_err()
                .to_string()
                .contains("wrong passphrase")
        );
        assert!(open("").is_err());
        // Cut off exactly between two chunks, a flipped bit, and an added chunk.
        fs::write(&a, &good[..good.len() - CHUNK - TAG]).unwrap();
        assert!(open(PASS).is_err());
        let mut bad = good.clone();
        *bad.last_mut().unwrap() ^= 1;
        fs::write(&a, &bad).unwrap();
        assert!(open(PASS).is_err());
        fs::write(&a, [good.as_slice(), &good[good.len() - 100..]].concat()).unwrap();
        assert!(open(PASS).is_err());
        // A header asking for gigabytes of memory.
        let at = good.windows(3).position(|w| w == b" 8\n").unwrap();
        fs::write(&a, [&good[..at], b" 30\n", &good[at + 3..]].concat()).unwrap();
        assert!(open(PASS).unwrap_err().to_string().contains("memory"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
