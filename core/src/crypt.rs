//! zip 암호 — 만들 때는 AES-256(WinZip AE-2)만 쓰고, 풀 때는 AES 와 옛 방식(ZipCrypto)을 모두 읽는다.

use crate::lang::t;
use crate::{Error, Res};
use aes::cipher::{KeyIvInit, StreamCipher};
use hmac::{Hmac, Mac};
use sha1::Sha1;

type Ctr128 = ctr::Ctr128LE<aes::Aes128>;
type Ctr192 = ctr::Ctr128LE<aes::Aes192>;
type Ctr256 = ctr::Ctr128LE<aes::Aes256>;

pub const MAC_LEN: usize = 10;

enum Stream {
    A128(Box<Ctr128>),
    A192(Box<Ctr192>),
    A256(Box<Ctr256>),
}

/// AES 로 암호화하거나 풀면서 확인값(HMAC)을 함께 구한다.
pub struct Aes {
    stream: Stream,
    mac: Hmac<Sha1>,
}

/// 세기 1·2·3 = 128·192·256비트.
pub fn salt_len(strength: u8) -> usize {
    4 + 4 * strength as usize
}

impl Aes {
    /// 열쇠를 만들고, 암호가 맞는지 보는 두 바이트를 함께 돌려준다.
    pub fn new(password: &[u8], salt: &[u8], strength: u8) -> Res<(Aes, [u8; 2])> {
        let key_len = 8 + 8 * strength as usize;
        let mut k = vec![0u8; key_len * 2 + 2];
        pbkdf2::pbkdf2_hmac::<Sha1>(password, salt, 1000, &mut k);
        let mut iv = [0u8; 16];
        iv[0] = 1;
        let key = &k[..key_len];
        let bad = |_| Error::Bad(t("암호 열쇠 길이", "password key length").into());
        let stream = match strength {
            1 => Stream::A128(Box::new(Ctr128::new_from_slices(key, &iv).map_err(bad)?)),
            2 => Stream::A192(Box::new(Ctr192::new_from_slices(key, &iv).map_err(bad)?)),
            3 => Stream::A256(Box::new(Ctr256::new_from_slices(key, &iv).map_err(bad)?)),
            _ => return Err(Error::Bad(t("알 수 없는 AES 세기", "Unknown AES strength").into())),
        };
        let mac = <Hmac<Sha1> as Mac>::new_from_slice(&k[key_len..key_len * 2])
            .map_err(|_| Error::Bad(t("암호 열쇠 길이", "password key length").into()))?;
        Ok((Aes { stream, mac }, [k[key_len * 2], k[key_len * 2 + 1]]))
    }

    fn apply(&mut self, data: &mut [u8]) {
        match &mut self.stream {
            Stream::A128(s) => s.apply_keystream(data),
            Stream::A192(s) => s.apply_keystream(data),
            Stream::A256(s) => s.apply_keystream(data),
        }
    }

    pub fn encrypt(&mut self, data: &mut [u8]) {
        self.apply(data);
        self.mac.update(data);
    }

    pub fn decrypt(&mut self, data: &mut [u8]) {
        self.mac.update(data);
        self.apply(data);
    }

    pub fn finish(self) -> [u8; MAC_LEN] {
        let full = self.mac.finalize().into_bytes();
        let mut out = [0; MAC_LEN];
        out.copy_from_slice(&full[..MAC_LEN]);
        out
    }
}

pub fn random_salt() -> Res<[u8; 16]> {
    let mut s = [0; 16];
    getrandom::fill(&mut s).map_err(|e| Error::Unsupported(crate::tf!("난수를 얻지 못함: {e}", "Could not get random numbers: {e}")))?;
    Ok(s)
}

/// 옛 zip 암호. 약해서 풀기에만 쓴다.
pub struct ZipCrypto(u32, u32, u32);

fn crc_byte(crc: u32, b: u8) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            (0..8).fold(i as u32, |c, _| if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 })
        })
    });
    t[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8)
}

impl ZipCrypto {
    pub fn new(password: &[u8]) -> Self {
        let mut z = ZipCrypto(0x1234_5678, 0x2345_6789, 0x3456_7890);
        for &b in password {
            z.update(b);
        }
        z
    }

    fn update(&mut self, b: u8) {
        self.0 = crc_byte(self.0, b);
        self.1 = self.1.wrapping_add(self.0 & 0xff).wrapping_mul(134_775_813).wrapping_add(1);
        self.2 = crc_byte(self.2, (self.1 >> 24) as u8);
    }

    pub fn decrypt(&mut self, data: &mut [u8]) {
        for b in data {
            let t = (self.2 | 2) & 0xffff;
            *b ^= ((t.wrapping_mul(t ^ 1)) >> 8) as u8;
            self.update(*b);
        }
    }
}

/// 암호를 바이트로 바꾸는 방법은 프로그램마다 다르다 — UTF-8 을 먼저, 한글이면 CP949 도 해 본다.
pub fn password_forms(password: &str) -> Vec<Vec<u8>> {
    let mut v = vec![password.as_bytes().to_vec()];
    if !password.is_ascii() {
        let (b, _, bad) = encoding_rs::EUC_KR.encode(password);
        if !bad {
            v.push(b.into_owned());
        }
    }
    v
}
