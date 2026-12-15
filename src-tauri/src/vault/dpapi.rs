use zeroize::Zeroizing;

use crate::{error::Result, win32::data_protection};

pub(crate) fn encrypt(plaintext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    data_protection::transform(plaintext, true)
}

pub(crate) fn decrypt(ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    data_protection::transform(ciphertext, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trip_and_tamper_rejection() {
        let plaintext = b"synthetic vault data for this Windows user";
        let mut encrypted = encrypt(plaintext).unwrap();
        assert_ne!(encrypted.as_slice(), plaintext);
        assert_eq!(decrypt(&encrypted).unwrap().as_slice(), plaintext);
        assert!(decrypt(b"not a DPAPI blob").is_err());
        let middle = encrypted.len() / 2;
        encrypted[middle] ^= 1;
        assert!(decrypt(&encrypted).is_err());
    }
}
