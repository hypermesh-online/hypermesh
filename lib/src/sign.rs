// Copyright © 2026 Hypermesh Foundation. All rights reserved.
// Licensed under the Business Source License 1.1.
// See the LICENSE file in the repository root for full license text.

//! Signatures. Nothing else in HyperMesh signs or checks one.
//!
//! The first byte of a key or signature says which algorithm it is of, so another can take over
//! while everything signed before stays readable. FALCON-1024's own encodings begin with a byte that
//! nothing else uses, and stand as they are. What NIST makes of FALCON in FIPS 206 will hash
//! differently: it becomes an algorithm of its own here, with a first byte of its own.
//!
//! A node may change its key and stay the same node. Its public key is then a line: its first key,
//! and each later one signed with the key before it. Its id is the hash of the first.

use std::fmt;

use fn_dsa::{
    sign_key_size, signature_size, vrfy_key_size, DomainContext, HashIdentifier, KeyPairGenerator,
    KeyPairGeneratorStandard, SigningKey as _, SigningKeyStandard, VerifyingKey as _,
    VerifyingKeyStandard, DOMAIN_NONE, FN_DSA_LOGN_1024, HASH_ID_ORIGINAL_FALCON,
};
use rand_core::OsRng;
use zeroize::Zeroizing;

pub const PUBLIC: usize = vrfy_key_size(FN_DSA_LOGN_1024);
pub const SECRET: usize = sign_key_size(FN_DSA_LOGN_1024);
pub const SIGNATURE: usize = signature_size(FN_DSA_LOGN_1024);

/// First byte of a public key that has followed others.
const LINE: u8 = 0x4c;
/// A longer line is refused: whoever checks a signature checks every step of the line.
const MAX_CHANGES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Algorithm {
    /// As submitted to NIST, before it became a standard.
    Falcon1024,
    /// Another algorithm for the gate, to try a change of algorithm with. In no released program.
    #[cfg(feature = "trial-algorithm")]
    Trial,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureError {
    /// Of an algorithm that this version does not have. The first byte.
    Unknown(u8),
    Malformed(&'static str),
    /// Not signed with this key, or something else was.
    Wrong,
}

impl fmt::Display for SignatureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(kind) => write!(
                f,
                "signature algorithm 0x{kind:02x} is not known to this version of HyperMesh; a \
                 newer one may know it"
            ),
            Self::Malformed(what) => write!(f, "malformed {what}"),
            Self::Wrong => write!(f, "the signature does not fit"),
        }
    }
}

impl std::error::Error for SignatureError {}

type Result<T> = std::result::Result<T, SignatureError>;

impl Algorithm {
    pub const ALL: &'static [Self] = &[
        Self::Falcon1024,
        #[cfg(feature = "trial-algorithm")]
        Self::Trial,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Falcon1024 => "falcon-1024",
            #[cfg(feature = "trial-algorithm")]
            Self::Trial => "trial",
        }
    }

    /// What stands before the library's encoding of a key or signature.
    fn head(self) -> &'static [u8] {
        match self {
            Self::Falcon1024 => &[],
            #[cfg(feature = "trial-algorithm")]
            Self::Trial => &[0x71],
        }
    }

    /// The first bytes of its public keys, secret keys and signatures.
    fn first_bytes(self) -> [u8; 3] {
        match self {
            Self::Falcon1024 => [0x0a, 0x5a, 0x3a],
            #[cfg(feature = "trial-algorithm")]
            Self::Trial => [0x71; 3],
        }
    }

    fn hashing(self) -> (DomainContext<'static>, HashIdentifier<'static>) {
        match self {
            Self::Falcon1024 => (DOMAIN_NONE, HASH_ID_ORIGINAL_FALCON),
            #[cfg(feature = "trial-algorithm")]
            Self::Trial => (DomainContext(b"trial"), fn_dsa::HASH_ID_RAW),
        }
    }

    /// The algorithm that `encoded` is of, and what follows the head. `part`: see `first_bytes`.
    fn of(encoded: &[u8], part: usize) -> Result<(Self, &[u8])> {
        const PARTS: [&str; 3] = ["public key", "secret key", "signature"];
        let first = *encoded
            .first()
            .ok_or(SignatureError::Malformed(PARTS[part]))?;
        let known = Self::ALL.iter().find(|it| it.first_bytes()[part] == first);
        let known = *known.ok_or(SignatureError::Unknown(first))?;
        Ok((known, &encoded[known.head().len()..]))
    }

    fn encode(self, native: &[u8]) -> Vec<u8> {
        [self.head(), native].concat()
    }

    fn public_len(self) -> usize {
        self.head().len() + PUBLIC
    }
}

/// A node's key: the secret, and the public key that goes with it.
pub struct SigningKey {
    public: Vec<u8>,
    secret: Zeroizing<Vec<u8>>,
}

impl SigningKey {
    pub fn generate() -> Self {
        Self::generate_of(Algorithm::Falcon1024)
    }

    pub fn generate_of(algorithm: Algorithm) -> Self {
        let mut secret = Zeroizing::new([0; SECRET]);
        let mut public = [0; PUBLIC];
        KeyPairGeneratorStandard::default().keygen(
            FN_DSA_LOGN_1024,
            &mut OsRng,
            &mut secret[..],
            &mut public,
        );
        Self {
            public: algorithm.encode(&public),
            secret: Zeroizing::new(algorithm.encode(&secret[..])),
        }
    }

    /// As it was kept: `public_key` and `secret_bytes`. Fails unless they belong together.
    pub fn from_parts(public: Vec<u8>, secret: Vec<u8>) -> Result<Self> {
        let key = Self {
            public,
            secret: Zeroizing::new(secret),
        };
        let (algorithm, native) = key.native()?;
        let mut belongs = [0; PUBLIC];
        native.to_verifying_key(&mut belongs);
        let current = Line::read(&key.public)?.current();
        if *current != algorithm.encode(&belongs) {
            return Err(SignatureError::Malformed(
                "key: the public one is another's",
            ));
        }
        Ok(key)
    }

    pub fn public_key(&self) -> &[u8] {
        &self.public
    }

    pub fn secret_bytes(&self) -> &[u8] {
        &self.secret
    }

    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>> {
        sign(&self.secret, message)
    }

    /// The key that follows this one, for the same node.
    pub fn successor(&self, algorithm: Algorithm) -> Result<Self> {
        let next = Self::generate_of(algorithm);
        let line = Line::read(&self.public)?;
        if line.steps.len() >= MAX_CHANGES {
            return Err(SignatureError::Malformed("key: changed too often"));
        }
        let mut public = self.public.clone();
        if public[0] != LINE {
            public.insert(0, LINE);
        }
        let signature = self.sign(&step(&public, &next.public))?;
        public.extend(&next.public);
        public.extend((signature.len() as u16).to_be_bytes());
        public.extend(signature);
        Ok(Self { public, ..next })
    }

    fn native(&self) -> Result<(Algorithm, SigningKeyStandard)> {
        native(&self.secret)
    }
}

fn native(secret: &[u8]) -> Result<(Algorithm, SigningKeyStandard)> {
    let (algorithm, native) = Algorithm::of(secret, 1)?;
    let native = SigningKeyStandard::decode(native);
    let native = native.filter(|key| key.get_logn() == FN_DSA_LOGN_1024);
    Ok((
        algorithm,
        native.ok_or(SignatureError::Malformed("secret key"))?,
    ))
}

/// Sign `message` with a secret key as `SigningKey::secret_bytes` gives it.
pub fn sign(secret: &[u8], message: &[u8]) -> Result<Vec<u8>> {
    let (algorithm, mut key) = native(secret)?;
    let (domain, hash) = algorithm.hashing();
    let mut signature = [0; SIGNATURE];
    key.sign(&mut OsRng, &domain, &hash, message, &mut signature);
    let filled = signature.iter().rposition(|byte| *byte != 0);
    // The library fills up with zeros. Left out, as they always were, there is one way to write a
    // signature: the last byte of one is never zero.
    Ok(algorithm.encode(&signature[..=filled.unwrap_or_default()]))
}

/// Whether `signature` is one of `message` by the present key of `public`.
pub fn check(public: &[u8], message: &[u8], signature: &[u8]) -> Result<()> {
    let line = Line::read(public)?;
    line.check()?;
    check_one(line.current(), message, signature)
}

/// Whether `public` is a key, of an algorithm known here, and each of its changes was signed.
pub fn check_key(public: &[u8]) -> Result<()> {
    Line::read(public)?.check()
}

/// As [`check`], for those who need no reason.
pub fn is_signed(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    check(public, message, signature).is_ok()
}

/// The hash of the first key of `public`: the id of the node it belongs to.
pub fn node_id(public: &[u8]) -> [u8; 32] {
    // Of something that is no key, an id that no node has.
    *blake3::hash(first_key(public)).as_bytes()
}

/// Whether `later` is `earlier` or a key that came after it.
pub fn follows(later: &[u8], earlier: &[u8]) -> bool {
    let line_of = |key: &[u8]| match key.first() {
        Some(&LINE) => key.to_vec(),
        _ => [&[LINE], key].concat(),
    };
    line_of(later).starts_with(&line_of(earlier))
        && Line::read(later).is_ok_and(|it| it.check().is_ok())
}

/// As [`is_signed`], by the present key or one that the same node had before it. For what the node
/// signed a while ago, and only where nobody else could have put it.
pub fn was_signed(public: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let Ok(line) = Line::read(public) else {
        return false;
    };
    let mut keys = std::iter::once(line.first).chain(line.steps.iter().map(|step| step.next));
    line.check().is_ok() && keys.any(|key| check_one(key, message, signature).is_ok())
}

/// One change of a node's key.
pub struct Change<'a> {
    /// The public key before, and after.
    pub before: &'a [u8],
    pub after: &'a [u8],
    /// By the key before.
    pub signature: &'a [u8],
}

impl Change<'_> {
    pub fn is_of_algorithm(&self) -> bool {
        let of = |key| Line::read(key).and_then(|line| Algorithm::of(line.current(), 0));
        matches!((of(self.before), of(self.after)), (Ok(a), Ok(b)) if a.0 != b.0)
    }
}

/// The changes that made `public`, oldest first.
pub fn changes(public: &[u8]) -> Vec<Change<'_>> {
    let steps = Line::read(public).map_or(Vec::new(), |line| line.steps);
    let end = |step: &Step| step.before.len() + step.next.len() + 2 + step.signature.len();
    let of = |(nth, step): (usize, &Step<'_>)| Change {
        // Alone, the first key is written without the byte in front.
        before: &public[usize::from(nth == 0)..step.before.len()],
        after: &public[..end(step)],
        signature: &public[end(step) - step.signature.len()..end(step)],
    };
    steps.iter().enumerate().map(of).collect()
}

/// The first key of `public`.
pub fn first_key(public: &[u8]) -> &[u8] {
    Line::read(public).map_or(public, |line| line.first)
}

/// The keys in a public key: the first, and what came after it.
struct Line<'a> {
    first: &'a [u8],
    steps: Vec<Step<'a>>,
}

struct Step<'a> {
    /// The line up to here.
    before: &'a [u8],
    next: &'a [u8],
    signature: &'a [u8],
}

/// What the present key signs to name the `next`.
fn step(before: &[u8], next: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new_derive_key("HyperMesh 2026-12-30 next key of a node");
    hasher.update(&(before.len() as u64).to_be_bytes());
    *hasher.update(before).update(next).finalize().as_bytes()
}

impl<'a> Line<'a> {
    /// The parts of `public`. Whether each key was named by the one before is for `check`.
    fn read(public: &'a [u8]) -> Result<Self> {
        const CUT: SignatureError = SignatureError::Malformed("public key");
        if public.first() != Some(&LINE) {
            let (first, rest) = one_key(public)?;
            let steps = Vec::new();
            return if rest.is_empty() {
                Ok(Self { first, steps })
            } else {
                Err(CUT)
            };
        }
        let (first, mut rest) = one_key(&public[1..])?;
        let mut steps = Vec::new();
        while !rest.is_empty() {
            let before = &public[..public.len() - rest.len()];
            let (next, after) = one_key(rest)?;
            let (length, after) = after.split_first_chunk::<2>().ok_or(CUT)?;
            let length = u16::from_be_bytes(*length).into();
            let (signature, after) = after.split_at_checked(length).ok_or(CUT)?;
            steps.push(Step {
                before,
                next,
                signature,
            });
            rest = after;
            if steps.len() > MAX_CHANGES {
                return Err(SignatureError::Malformed("public key: changed too often"));
            }
        }
        // A line of one key would be another way to write that key.
        if steps.is_empty() {
            Err(CUT)
        } else {
            Ok(Self { first, steps })
        }
    }

    fn current(&self) -> &'a [u8] {
        self.steps.last().map_or(self.first, |step| step.next)
    }

    fn check(&self) -> Result<()> {
        let mut signer = self.first;
        for it in &self.steps {
            check_one(signer, &step(it.before, it.next), it.signature)?;
            signer = it.next;
        }
        Ok(())
    }
}

/// The key that `bytes` begin with, and the rest.
fn one_key(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let (algorithm, _) = Algorithm::of(bytes, 0)?;
    bytes
        .split_at_checked(algorithm.public_len())
        .ok_or(SignatureError::Malformed("public key"))
}

fn check_one(key: &[u8], message: &[u8], signature: &[u8]) -> Result<()> {
    let (algorithm, key) = Algorithm::of(key, 0)?;
    let (signed_with, signature) = Algorithm::of(signature, 2)?;
    if signed_with != algorithm {
        return Err(SignatureError::Wrong);
    }
    if signature.len() > SIGNATURE || signature.last() == Some(&0) {
        return Err(SignatureError::Malformed("signature"));
    }
    let key = VerifyingKeyStandard::decode(key).ok_or(SignatureError::Malformed("public key"))?;
    let mut full = [0; SIGNATURE];
    full[..signature.len()].copy_from_slice(signature);
    let (domain, hash) = algorithm.hashing();
    let fits = key.verify(&full, &domain, &hash, message);
    fits.then_some(()).ok_or(SignatureError::Wrong)
}

#[cfg(test)]
#[path = "tests/sign.rs"]
mod tests;
