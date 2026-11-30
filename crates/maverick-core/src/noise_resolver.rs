//! Snow 0.10's built-in X25519 backend requires Dalek 4.x. Use the same
//! Montgomery operations from patched Dalek for the optional Noise suite.
use curve25519_dalek::montgomery::MontgomeryPoint;
use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::{CryptoResolver, RingResolver};
use snow::types::{Cipher, Dh, Hash, Random};
use zeroize::Zeroizing;

pub(crate) struct NoiseResolver;

impl CryptoResolver for NoiseResolver {
    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        match choice {
            DHChoice::Curve25519 => Some(Box::new(X25519::default())),
            _ => None,
        }
    }

    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        RingResolver.resolve_rng()
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        RingResolver.resolve_hash(choice)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        RingResolver.resolve_cipher(choice)
    }
}

#[derive(Default)]
struct X25519 {
    private: Option<Zeroizing<[u8; 32]>>,
    public: [u8; 32],
}

impl Dh for X25519 {
    fn name(&self) -> &'static str {
        "25519"
    }

    fn pub_len(&self) -> usize {
        32
    }

    fn priv_len(&self) -> usize {
        32
    }

    fn set(&mut self, key: &[u8]) {
        // Both Maverick callers supply a typed 32-byte local key.
        let key = Zeroizing::new(key.try_into().expect("local Noise key must be 32 bytes"));
        self.public = MontgomeryPoint::mul_base_clamped(*key).to_bytes();
        self.private = Some(key);
    }

    fn generate(&mut self, rng: &mut dyn Random) -> Result<(), snow::Error> {
        let mut key = Zeroizing::new([0u8; 32]);
        rng.try_fill_bytes(key.as_mut())?;
        self.set(key.as_ref());
        Ok(())
    }

    fn pubkey(&self) -> &[u8] {
        &self.public
    }

    fn privkey(&self) -> &[u8] {
        self.private.as_ref().map_or(&[], |key| key.as_slice())
    }

    fn dh(&self, peer: &[u8], out: &mut [u8]) -> Result<(), snow::Error> {
        let key = self.private.as_ref().ok_or(snow::Error::Dh)?;
        // Snow passes a scratch buffer sized for its largest supported DH key.
        let peer = peer.first_chunk::<32>().ok_or(snow::Error::Dh)?;
        let out = out.first_chunk_mut::<32>().ok_or(snow::Error::Dh)?;
        *out = MontgomeryPoint(*peer).mul_clamped(**key).to_bytes();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailedRng;

    impl Random for FailedRng {
        fn try_fill_bytes(&mut self, _: &mut [u8]) -> Result<(), snow::Error> {
            Err(snow::Error::Rng)
        }
    }

    #[test]
    fn noise_dh_propagates_rng_failure_without_installing_a_key() {
        let mut dh = X25519::default();
        assert!(matches!(dh.generate(&mut FailedRng), Err(snow::Error::Rng)));
        assert!(dh.privkey().is_empty());
        let mut output = [1; 32];
        assert!(matches!(dh.dh(&[0; 32], &mut output), Err(snow::Error::Dh)));
        assert_eq!(output, [1; 32]);
    }
}
