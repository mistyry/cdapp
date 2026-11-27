use std::fmt::Write as _;
use std::sync::OnceLock;

use aws_lc_rs::cipher::{AES_256, DecryptionContext, PaddedBlockDecryptingKey, UnboundCipherKey};
use aws_lc_rs::iv::FixedLength;
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::{
    KeyPair, OAEP_SHA256_MGF1SHA256, OaepPublicEncryptingKey, PublicEncryptingKey,
};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_SHA256};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE, URL_SAFE_NO_PAD};
use md5::{Digest as _, Md5};
use serde_json::Value;

use crate::error::{AppError, AppResult};

pub(crate) const MAX_PASSWORD_BYTES: usize = 190;

const SIGN_PRIV_PKCS8_B64: &str = "MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQC/dbSx0kagPRmhBdaExF7PPTr4CEc0wNE/pZQXjZwIIiaGruKgw4fPS/steNZLmLo/223cUcW17Vza/hhvhY9byP4spq9aEGdUjDYHHyBynlUYTdkbcYm2IeCQnQ99uZOPvL/Z6bJIVUXfCp2I+8hzslK7aIjNgf15YfHXdi6MPic+6lFCYk38RK+OKXlq4jZxHvM4igVxJcCwU+dP1D0Y9D/ne4WIijSIz9HTx9ANc3YeR4cxN98loo9zc11cR677midk3Z6Qn0BsHeQ48wtz8l1LgYUFiaQKUS7LbtbkfYOHBDDRMi4HQxTZmxh357jaeBNRep4Fij2dUqtkc1lRAgMBAAECggEAUQEsAlBFMWaogUhHCsVKl8QAPxDBj8BEx/j2P0Da01YflrxHhl00CLDNBOArSrDDnGDqilzOmbpjnwQCsqx/iwXvBFVBu4lVLqBj+39f6x6yQiYtxT60VSrgKE9LTpZFqHrjcP8/PvtVJJkJLfvZQ5ofBsujlc95vvGBsPd/mjW2LPc0+qYGMvSuySQuCmsy5jHA9zLn6TNgAuC6dDhjfD8ovNkPUt7BQn6LyvBj+Zu3mYzVSDO6aZcyzPe4hakwnFHQ/BDpgLuv+JKKHhdKbJcsgX+00oVGDThqivKqY7MiyQIOEvO/AZIVTVIyXwYfsYZUg4noghpOoq2AEJi/QQKBgQDpQu59XGfN3cbW6n/lOTtkXLL8JSUapjY+5esir150JMxEDEnMuAwpdIxVT0OJdtjHCgMO//3vR57Af3PBCqjO9QDXhrXvwh4yDmaI8RYRZQibc1HbVsFFE5xP2c2bZcVjU9QIowt03gYSUakmxNtCM0vutKymejDvgp57PQGAJwKBgQDSH5vKkydAhCuyjCW+5e7u31jX0vPFdI/+jpNWFgUAv9aw/6omUCQLEU+dhP6/CT0Ej5LFsv1Y6+LAlfNyY+wTO+dVWl7hBDn+9rtR9+7ri7js5htd4aczzmSWO/WIGnCRr2BlcCpl8fsQIHirE+AC6sXdUey6uGCvL0XQvntNxwKBgD63nVIdh1eF2tGsSWkDg2GPvxwmjJxmtk0hGqC/0ECgKD/fofQmRDbdPGIvprQOPWj+2yWsVMWCVz/gxOnRiOPkYi6Q7NgjNGU3FACb+dgBd1f8oLS91cdR54RcxniS24jCYE9WL11j2PQR+s4OvflFu5PaBlXYotGzKBNwqrefAoGBAICKzaeTdgPF12WWztCFoTGIeLUvW+mDcUNsvT2AovbeZNxKyzA8/o+2u1nFroH3iNhtbIB9CveG9mSSVye3cQgjMVXJvxkwmLoc/mMapZJ7G1nxOvSnwr2ymV4+t+nXIt48x1/GymkrK0emVatysSuXrAvEvmlLufnxlWgp3wypAoGAGWO0G5EC/Ub7eMutFTuKM3OqZe1QfsA0czqSmRm6BxJScsZ1FUxaTfhgt/gukhcI8VSOLB9V45zOz9ZDurh5OCDhNYaGJWgvkSUQyywAM0S/ZM6xQ4RdUa3ul7iIFitxwZHBPJvIF1zlc5pD+rje+rlKfKY1WLUGaXs5QRXfEr4=";

const PWD_PUB_SPKI_B64: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwf935Evk12yBMDq5u+2WGXG7rI80+WTu5BQXVnMm2HRZWKmOEdjW5XG4WhsbidDF2hhxO4emVqRlEE+EAZ8Ro936fk+oDvuYcLGbe/AUhgkb/uCldl32inF7dYXuONb+eigNSlGjapv8Ef//rFi0srg1dJg7/j8IQBm2RC5Hgd98+7QKokpjZHQmi+WpYAyaW7rZk1s6Ac6vZiAAq8HEa+eaEFTeQBcxrgYMwL65FfNFomh3Xvd1tMMtTx+dp4dfARfJB8UHhC8/xsUlHp14KYg4YRq9eRelnM/pV1ZXEAjPCbl6hwEsGrxWz40m+OeVsEZy+XGcoeeZfZ5dbTsicQIDAQAB";

fn sign_key() -> AppResult<&'static KeyPair> {
    static KEY: OnceLock<Result<KeyPair, String>> = OnceLock::new();
    let res = KEY.get_or_init(|| {
        let der = STANDARD
            .decode(SIGN_PRIV_PKCS8_B64)
            .map_err(|e| format!("签名私钥解码失败：{e}"))?;
        KeyPair::from_pkcs8(&der).map_err(|e| format!("签名私钥加载失败：{e}"))
    });
    res.as_ref().map_err(|e| AppError::Other(e.clone()))
}

fn oaep_key() -> AppResult<&'static OaepPublicEncryptingKey> {
    static KEY: OnceLock<Result<OaepPublicEncryptingKey, String>> = OnceLock::new();
    let res = KEY.get_or_init(|| {
        let der = STANDARD
            .decode(PWD_PUB_SPKI_B64)
            .map_err(|e| format!("加密公钥解码失败：{e}"))?;
        let pub_key =
            PublicEncryptingKey::from_der(&der).map_err(|e| format!("加密公钥加载失败：{e}"))?;
        OaepPublicEncryptingKey::new(pub_key).map_err(|e| format!("加密公钥初始化失败：{e}"))
    });
    res.as_ref().map_err(|e| AppError::Other(e.clone()))
}

pub(crate) fn sign_request(target: &str, body: &str, timestamp_ms: i64) -> AppResult<String> {
    let mut hasher = Md5::new();
    hasher.update(target.as_bytes());
    hasher.update(body.as_bytes());
    let digest = hasher.finalize();
    let mut payload = String::with_capacity(56);
    for b in digest {
        let _ = write!(payload, "{b:02x}");
    }
    let _ = write!(payload, "{timestamp_ms}");

    let key = sign_key()?;
    let mut sig = vec![0u8; key.public_key().modulus_len()];
    let rng = SystemRandom::new();
    key.sign(&RSA_PKCS1_SHA256, &rng, payload.as_bytes(), &mut sig)
        .map_err(|_| AppError::Other("请求签名失败".into()))?;
    Ok(STANDARD.encode(sig))
}

pub(crate) fn encrypt_password(password: &str) -> AppResult<String> {
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(AppError::Other(format!(
            "密码长度不能超过 {MAX_PASSWORD_BYTES} 字节"
        )));
    }
    let key = oaep_key()?;
    let mut out = vec![0u8; key.ciphertext_size()];
    let encrypted = key
        .encrypt(&OAEP_SHA256_MGF1SHA256, password.as_bytes(), &mut out, None)
        .map_err(|_| AppError::Other("密码加密失败".into()))?;
    Ok(STANDARD.encode(encrypted))
}

const SYS_SETTINGS_KEY_B64: &str = "blkzbXhVeHMxSkNYN3NQNFlyZDVZRGF5WEc2NVRQSHI=";
const SYS_SETTINGS_IV_B64: &str = "8ypRJNyK5KY4IDb3ZMTekQ==";

pub(crate) fn decrypt_system_settings(ciphertext: &str) -> AppResult<Value> {
    let clean: String = ciphertext.chars().filter(|c| !c.is_whitespace()).collect();
    let mut buf = URL_SAFE
        .decode(&clean)
        .or_else(|_| URL_SAFE_NO_PAD.decode(&clean))
        .or_else(|_| STANDARD.decode(&clean))
        .map_err(|e| AppError::Format(format!("系统配置解码失败：{e}")))?;
    let key_bytes = STANDARD
        .decode(SYS_SETTINGS_KEY_B64)
        .map_err(|_| AppError::Other("系统配置密钥无效".into()))?;
    let iv_vec = STANDARD
        .decode(SYS_SETTINGS_IV_B64)
        .map_err(|_| AppError::Other("系统配置 IV 无效".into()))?;
    let iv: [u8; 16] = iv_vec
        .try_into()
        .map_err(|_| AppError::Other("系统配置 IV 长度无效".into()))?;
    let unbound = UnboundCipherKey::new(&AES_256, &key_bytes)
        .map_err(|_| AppError::Other("系统配置解密器初始化失败".into()))?;
    let key = PaddedBlockDecryptingKey::cbc_pkcs7(unbound)
        .map_err(|_| AppError::Other("系统配置解密模式初始化失败".into()))?;
    let plain = key
        .decrypt(&mut buf, DecryptionContext::Iv128(FixedLength::from(iv)))
        .map_err(|_| AppError::Format("系统配置解密失败".into()))?;
    Ok(serde_json::from_slice(plain)?)
}

#[must_use]
pub(crate) fn new_uuid_v4() -> String {
    let mut bytes = rand::random::<[u8; 16]>();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_request_matches_reference_vectors() {
        let sig1 = sign_request("/login/v1/loginCheck", "", 1_763_277_000_000).unwrap();
        assert_eq!(
            sig1,
            "Y+BFcIRR6KW65ZlfHFt/VtzU2ri8Kl3qFTYPeARw+wNIhyLY71FBPFTDC5aLmkVbAZWi4qbMkp8bNA8zdXkXpAS0KFXRiQinACpmN2MHqFtxCRZMtexcJdh8X16IXwNNXBxgK8humHNv9UvDctnLH7owr2bS8M7mBbTk7vruXEW5m7AP1RPnoLR08zLFYAs9+M1o3b97MplbOjwHFid9zkqVsIBBQJqRsYZzZW9fn4pprjnYYcdqi7ml/zKkydZT3AwIIl2MKsHxWheZ8bwctElKshZ+2it372sxS+dBsYM+/S2LCTXGNTfiUA9/SB6L1imGExrI7XBcQsJBXcGWKw=="
        );

        let sig2 = sign_request(
            "/client/v1/sms/v2/sendSmsCode",
            r#"{"phone":"13800138000","country_code":"+86"}"#,
            1_763_277_000_123,
        )
        .unwrap();
        assert_eq!(
            sig2,
            "cSQ3qaBoGkuzBIHoki6TWThzjZJKSfFa8MaHifqIbzjYFxth0eaM3LXjXqWlu7tg+iPqxqy1J8I+nJyPTvFA7gabMqL8FyMEzHIMGkS68c0ql3RH48+OTGI0xOJEc99YBZzA7VzpfTONybKPFrNJ02ejtdB41VZNddUu8y2hZw4efrmwipFKTHQAGQcybOq2gG0xoT3nXdsVD8cCpDbA4bIm0KS4Kvjc9rlVO0DHOoVsXgzD7USFDw6kyZ2cyjBhiyKnP3mOquyY8AsIyRs6Lq5tNIyL4WPVwMFNCXJXxr5my6b2Bjs0nUq7ge4itLSNo0m8qviuu9s5rIoVrKgwTQ=="
        );
    }

    #[test]
    fn encrypt_password_produces_256_byte_ciphertext_and_enforces_limit() {
        let encoded = encrypt_password("test-password-123").unwrap();
        let raw = STANDARD.decode(encoded).unwrap();
        assert_eq!(raw.len(), 256);

        let max_ok = "a".repeat(MAX_PASSWORD_BYTES);
        assert_eq!(
            STANDARD
                .decode(encrypt_password(&max_ok).unwrap())
                .unwrap()
                .len(),
            256
        );

        let over_ascii = "a".repeat(MAX_PASSWORD_BYTES + 1);
        let err = encrypt_password(&over_ascii).unwrap_err();
        assert_eq!(err.to_string(), "密码长度不能超过 190 字节");

        let over_utf8 = "密".repeat(64);
        assert!(over_utf8.len() > MAX_PASSWORD_BYTES);
        assert_eq!(
            encrypt_password(&over_utf8).unwrap_err().to_string(),
            "密码长度不能超过 190 字节"
        );
    }

    #[test]
    fn uuid_v4_follows_rfc_4122() {
        let a = new_uuid_v4();
        let b = new_uuid_v4();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        let bytes = a.as_bytes();
        assert_eq!(bytes[8], b'-');
        assert_eq!(bytes[13], b'-');
        assert_eq!(bytes[18], b'-');
        assert_eq!(bytes[23], b'-');
        assert_eq!(bytes[14], b'4');
        assert!(matches!(bytes[19], b'8' | b'9' | b'a' | b'b'));
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase() || c == b'-')
        );
    }

    #[test]
    fn decrypt_system_settings_round_trips_url_safe_base64() {
        use aws_lc_rs::cipher::{EncryptionContext, PaddedBlockEncryptingKey};

        let key_bytes = STANDARD.decode(SYS_SETTINGS_KEY_B64).unwrap();
        let iv: [u8; 16] = STANDARD
            .decode(SYS_SETTINGS_IV_B64)
            .unwrap()
            .try_into()
            .unwrap();
        let unbound = UnboundCipherKey::new(&AES_256, &key_bytes).unwrap();
        let enc = PaddedBlockEncryptingKey::cbc_pkcs7(unbound).unwrap();
        let mut buf = br#"{"gameJson":"https://cdn.oopz.cn/game.json"}"#.to_vec();
        let _ = enc
            .less_safe_encrypt(&mut buf, EncryptionContext::Iv128(FixedLength::from(iv)))
            .unwrap();
        let encoded = URL_SAFE.encode(&buf);
        let parsed = decrypt_system_settings(&encoded).unwrap();
        assert_eq!(parsed["gameJson"], "https://cdn.oopz.cn/game.json");
    }
}
