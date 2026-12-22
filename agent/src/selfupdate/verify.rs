//! Checks that a release really comes from the Nexus maintainers before anything is installed.
//!
//! Each release carries `SHA256SUMS` and `SHA256SUMS.minisig`, a [minisign] signature made in
//! the release workflow with a key only the maintainers hold. Every Nexus binary has the public
//! key built in (or set in `[update] public_key`). The trusted comment of the signature names
//! the version, so an old signed release cannot be passed off as a newer one.
//!
//! [minisign]: https://jedisct1.github.io/minisign/

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;

/// A minisign public key.
#[derive(Clone, Debug)]
pub struct PublicKey {
    id: [u8; 8],
    key: VerifyingKey,
}

impl PublicKey {
    /// The base64 line of a minisign `.pub` file, or the whole file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let line = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with("untrusted comment:"))
            .ok_or("the update key is empty")?;
        let raw = B64.decode(line).map_err(|_| "the update key is not valid base64")?;
        if raw.len() != 42 || &raw[..2] != b"Ed" {
            return Err("the update key is not a minisign Ed25519 public key".into());
        }
        let id: [u8; 8] = raw[2..10].try_into().unwrap_or_default();
        let bytes: [u8; 32] = raw[10..42].try_into().map_err(|_| "bad update key")?;
        let key = VerifyingKey::from_bytes(&bytes).map_err(|_| "the update key is not a valid Ed25519 key")?;
        Ok(Self { id, key })
    }

    /// Key id as minisign prints it.
    pub fn id(&self) -> String {
        let mut id = self.id;
        id.reverse();
        hex::encode_upper(id)
    }
}

/// Verifies a minisign signature over `data` and returns its trusted comment.
pub fn verify(key: &PublicKey, data: &[u8], signature: &str) -> Result<String, String> {
    let mut lines = signature.lines().map(|l| l.trim_end_matches('\r'));
    let first = lines.next().ok_or("the signature is empty")?;
    let sig_line = if first.starts_with("untrusted comment:") {
        lines.next().ok_or("the signature is cut off")?
    } else {
        first
    };
    let trusted = lines
        .next()
        .and_then(|l| l.strip_prefix("trusted comment: "))
        .ok_or("the signature has no trusted comment")?;
    let global = lines.next().ok_or("the signature is cut off")?;

    let raw = B64
        .decode(sig_line.trim())
        .map_err(|_| "the signature is not valid base64")?;
    if raw.len() != 74 {
        return Err("the signature has the wrong length".into());
    }
    if raw[2..10] != key.id {
        return Err("the release was signed with a different key than this Nexus trusts".into());
    }
    let sig = Signature::from_bytes(&raw[10..74].try_into().map_err(|_| "bad signature")?);
    // "ED" signs a BLAKE2b-512 hash of the file (minisign's default), "Ed" the file itself.
    let ok = match &raw[..2] {
        b"ED" => {
            use blake2::Digest;
            let hash = blake2::Blake2b512::digest(data);
            key.key.verify_strict(&hash, &sig).is_ok()
        }
        b"Ed" => key.key.verify_strict(data, &sig).is_ok(),
        _ => return Err("unknown signature algorithm".into()),
    };
    if !ok {
        return Err("the signature does not match: the release files were changed".into());
    }

    // The trusted comment is signed together with the signature, so it can't be swapped.
    let global = B64
        .decode(global.trim())
        .map_err(|_| "the signature is not valid base64")?;
    let global = Signature::from_bytes(
        &global
            .as_slice()
            .try_into()
            .map_err(|_| "the signature has the wrong length")?,
    );
    let mut signed = raw[10..74].to_vec();
    signed.extend_from_slice(trusted.as_bytes());
    key.key
        .verify_strict(&signed, &global)
        .map_err(|_| "the signature's comment was changed")?;
    Ok(trusted.to_owned())
}

/// Checks `SHA256SUMS` against its signature for exactly this version.
pub fn verify_sums(key: &PublicKey, sums: &[u8], signature: &str, version: &Version) -> Result<(), String> {
    let comment = verify(key, sums, signature)?;
    let expected = format!("nexus {version}");
    // minisign appends "\tfile:..." when no comment is given; ours is always set.
    if comment.trim() != expected {
        return Err(format!(
            "the signature is for \"{}\", not \"{expected}\"",
            comment.trim()
        ));
    }
    Ok(())
}

/// The SHA-256 (hex) of `file` in a `sha256sum` listing.
pub fn sum_for(sums: &str, file: &str) -> Option<[u8; 32]> {
    sums.lines().find_map(|l| {
        let (hash, name) = l.split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*').trim_end();
        if name != file {
            return None;
        }
        hex::decode(hash).ok()?.try_into().ok()
    })
}

/// `2.0.0-alpha.3` from a tag like `v2.0.0-alpha.3`.
pub fn parse_version(tag: &str) -> Option<Version> {
    Version::parse(tag.trim().trim_start_matches('v')).ok()
}

/// Is `candidate` newer than `current`? Pre-releases count (alpha.3 > alpha.2, 2.0.0 > rc.1).
pub fn is_newer(candidate: &Version, current: &str) -> bool {
    parse_version(current).is_none_or(|c| candidate > &c)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    // Keys and signatures in minisign's format, made with ed25519-dalek so no key file is kept.

    pub fn keypair() -> (ed25519_dalek::SigningKey, [u8; 8]) {
        (
            ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]),
            *b"\x01\x02\x03\x04\x05\x06\x07\x08",
        )
    }

    pub fn pubkey_text(sk: &ed25519_dalek::SigningKey, id: [u8; 8]) -> String {
        let mut raw = b"Ed".to_vec();
        raw.extend_from_slice(&id);
        raw.extend_from_slice(sk.verifying_key().as_bytes());
        format!("untrusted comment: minisign public key\n{}\n", B64.encode(raw))
    }

    pub fn sign(sk: &ed25519_dalek::SigningKey, id: [u8; 8], data: &[u8], comment: &str, prehash: bool) -> String {
        use ed25519_dalek::Signer;
        let sig = if prehash {
            use blake2::Digest;
            sk.sign(&blake2::Blake2b512::digest(data))
        } else {
            sk.sign(data)
        };
        let mut raw = if prehash { b"ED".to_vec() } else { b"Ed".to_vec() };
        raw.extend_from_slice(&id);
        raw.extend_from_slice(&sig.to_bytes());
        let mut g = sig.to_bytes().to_vec();
        g.extend_from_slice(comment.as_bytes());
        let global = sk.sign(&g);
        format!(
            "untrusted comment: signature from minisign secret key\n{}\ntrusted comment: {comment}\n{}\n",
            B64.encode(raw),
            B64.encode(global.to_bytes())
        )
    }

    const SUMS: &[u8] = b"0000000000000000000000000000000000000000000000000000000000000001  nexus-linux-amd64.tar.gz\n";

    #[test]
    fn accepts_a_good_signature() {
        let (sk, id) = keypair();
        let key = PublicKey::parse(&pubkey_text(&sk, id)).unwrap();
        let v = Version::parse("2.0.0-alpha.3").unwrap();
        for prehash in [true, false] {
            let sig = sign(&sk, id, SUMS, "nexus 2.0.0-alpha.3", prehash);
            verify_sums(&key, SUMS, &sig, &v).unwrap();
        }
        assert_eq!(key.id(), "0807060504030201");
    }

    #[test]
    fn rejects_tampering() {
        let (sk, id) = keypair();
        let key = PublicKey::parse(&pubkey_text(&sk, id)).unwrap();
        let v = Version::parse("2.0.0-alpha.3").unwrap();
        let sig = sign(&sk, id, SUMS, "nexus 2.0.0-alpha.3", true);

        // Changed file.
        let mut other = SUMS.to_vec();
        other[0] = b'f';
        assert!(verify_sums(&key, &other, &sig, &v).is_err());
        // Old release passed off as a newer one.
        let old = sign(&sk, id, SUMS, "nexus 2.0.0-alpha.1", true);
        assert!(verify_sums(&key, SUMS, &old, &v).unwrap_err().contains("not"));
        // Comment edited after signing.
        let edited = sig.replace("trusted comment: nexus 2.0.0-alpha.3", "trusted comment: nexus 9.9.9");
        assert!(verify(&key, SUMS, &edited).is_err());
        // Signed by someone else.
        let stranger = ed25519_dalek::SigningKey::from_bytes(&[9u8; 32]);
        let forged = sign(&stranger, id, SUMS, "nexus 2.0.0-alpha.3", true);
        assert!(verify_sums(&key, SUMS, &forged, &v).is_err());
        let other_id = sign(&stranger, [0; 8], SUMS, "nexus 2.0.0-alpha.3", true);
        assert!(
            verify_sums(&key, SUMS, &other_id, &v)
                .unwrap_err()
                .contains("different key")
        );
        // Garbage.
        assert!(verify(&key, SUMS, "").is_err());
        assert!(verify(&key, SUMS, "a\nb\nc\nd").is_err());
    }

    #[test]
    fn parses_keys() {
        assert!(PublicKey::parse("").is_err());
        assert!(PublicKey::parse("bm90IGEga2V5").is_err());
        let (sk, id) = keypair();
        let text = pubkey_text(&sk, id);
        let bare = text.lines().nth(1).unwrap();
        assert!(PublicKey::parse(bare).is_ok());
    }

    #[test]
    fn finds_sums() {
        let s = "ab".repeat(32) + "  nexus-linux-arm64.tar.gz\n" + &"cd".repeat(32) + " *nexus-src.tar.gz\n";
        assert_eq!(sum_for(&s, "nexus-linux-arm64.tar.gz"), Some([0xab; 32]));
        assert_eq!(sum_for(&s, "nexus-src.tar.gz"), Some([0xcd; 32]));
        assert_eq!(sum_for(&s, "nexus-linux-amd64.tar.gz"), None);
        assert_eq!(sum_for("zz  x", "x"), None);
    }

    #[test]
    fn compares_versions() {
        let v = |s| parse_version(s).unwrap();
        assert!(is_newer(&v("v2.0.0-alpha.3"), "2.0.0-alpha.2"));
        assert!(is_newer(&v("2.0.0-alpha.10"), "2.0.0-alpha.9"));
        assert!(is_newer(&v("2.0.0"), "2.0.0-rc.1"));
        assert!(!is_newer(&v("2.0.0-alpha.2"), "2.0.0-alpha.2"));
        assert!(!is_newer(&v("1.9.0"), "2.0.0-alpha.2"));
        assert!(parse_version("latest").is_none());
    }
}
