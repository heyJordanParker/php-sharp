//! Each key and signature is an example of RFC 7515, appendices A.2 and A.3, or of RFC 8037, appendix A, whose keys
//! OpenSSL's tools read from data/signature.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sharp_runtime::signature::Algorithm;
use sharp_runtime::signature::rsa_verifying_key;
use sharp_runtime::signature::sign;
use sharp_runtime::signature::signing_key;
use sharp_runtime::signature::verify;
use sharp_runtime::signature::verifying_key;

/// The claims of RFC 7515's examples, in base64url.
const CLAIMS: &str = "eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ";

/// The signature of RFC 7515, appendix A.2.
const RS256: &str = "cC4hiUPoj9Eetdgtv3hF80EGrhuB__dzERat0XF9g2VtQgr9PJbu3XOiZj5RZmh7AAuHIm4Bh-\
    0Qc_lF5YKt_O8W2Fp5jujGbds9uJdbF9CUAr7t1dnZcAcQjbKBYNX4BAynRFdiuB--\
    f_nZLgrnbyTyWzO75vRK5h6xBArLIARNPvkSjtQBMHlb1L07Qe7K0GarZRmB_eSN9383LcOLn6_dO--xi12jzDwusC-eOkHWEsqt\
    FZESc6BfI7noOPqvhJ1phCnvWh6IeYI2w9QOYEUipUTI8np6LbgGY9Fs98rqVt5AXLIhWkWywlVmtVrBp0igcN_IoypGlUPQGe77\
    Rw";

/// The signature of RFC 7515, appendix A.3.
const ES256: &str = "DtEhU3ljbEg8L38VWAfUAqOyKAM6-Xx-F4GawxaepmXFCgfTjDxw5djxLa8ISlSApmWQxfKTUJqPP3-Kg6NU1Q";

/// The signature of RFC 8037, appendix A.4.
const ED25519: &str = "hgyY0il_MGCjP0JzlnLWG1PPOt7-09PGcvMg3AIbQR6dWbhijcNR4ki4iylGjg5BhVsPt9g7sVvpAr_MuM0KAg";

/// The `n` of the RSA key of RFC 7515, appendix A.2.
const MODULUS: &str = "ofgWCuLjybRlzo0tZWJjNiuSfb4p4fAkd_wWJcyQoTbji9k0l8W26mPddxHmfHQp-Vaw-4qPCJrcS2mJPMEzP1Pt0Bm4d4QlL-\
    yRT-SFd2lZS-pCgNMsD1W_YpRPEwOWvG6b32690r2jZ47soMZo9wGzjb_7OMg0LOL-\
    bSf63kpaSHSXndS5z5rexMdbBYUsLA9e-KXBdQOS-\
    UTo7WTBEMa2R2CapHg665xsmtdVMTBQY4uDZlxvb3qCo5ZwKh9kG4LT6_I5IhlJH7aGhyxXFvUK-\
    DWNmoudF8NAco9_h9iaGNj8q2ethFkMLs91kzk2PAcDTW9gb54h4FRWyuXpoQ";

macro_rules! pem {
    ($name:literal) => {
        include_bytes!(concat!("data/signature/", $name, ".pem"))
    };
}

fn decoded(text: &str) -> Vec<u8> {
    URL_SAFE_NO_PAD.decode(text).unwrap_or_else(|error| panic!("{text}: {error}"))
}

/// What a token's signature signs: its header and claims, each in base64url.
fn signed(header: &str) -> Vec<u8> {
    format!("{}.{CLAIMS}", URL_SAFE_NO_PAD.encode(header)).into_bytes()
}

fn signs(algorithm: Algorithm, pem: &[u8]) -> Vec<u8> {
    signing_key(algorithm, pem).unwrap_or_else(|| panic!("{algorithm:?} refused its private key"))
}

fn verifies(algorithm: Algorithm, pem: &[u8]) -> Vec<u8> {
    verifying_key(algorithm, pem).unwrap_or_else(|| panic!("{algorithm:?} refused its public key"))
}

#[test]
fn rs256_gives_the_rfcs_signature_from_both_forms_of_the_key() {
    let message = signed(r#"{"alg":"RS256"}"#);
    for pem in [pem!("rsa").as_slice(), pem!("rsa_pkcs1")] {
        assert_eq!(sign(Algorithm::Rs256, &signs(Algorithm::Rs256, pem), &message), Some(decoded(RS256)));
    }
    for pem in [pem!("rsa_public").as_slice(), pem!("rsa_pkcs1_public")] {
        assert!(verify(Algorithm::Rs256, &verifies(Algorithm::Rs256, pem), &message, &decoded(RS256)));
    }
}

#[test]
fn ed25519_gives_the_rfcs_signature() {
    let message = b"eyJhbGciOiJFZERTQSJ9.RXhhbXBsZSBvZiBFZDI1NTE5IHNpZ25pbmc";
    let key = signs(Algorithm::EdDsa, pem!("ed25519"));

    assert_eq!(sign(Algorithm::EdDsa, &key, message), Some(decoded(ED25519)));
    assert!(verify(Algorithm::EdDsa, &verifies(Algorithm::EdDsa, pem!("ed25519_public")), message, &decoded(ED25519)));
}

/// An ES256 signature holds a random number, so each is another one.
#[test]
fn es256_verifies_the_rfcs_signature_and_its_own() {
    let message = signed(r#"{"alg":"ES256"}"#);
    let public = verifies(Algorithm::Es256, pem!("p256_public"));
    assert!(verify(Algorithm::Es256, &public, &message, &decoded(ES256)));

    let Some(signature) = sign(Algorithm::Es256, &signs(Algorithm::Es256, pem!("p256")), &message) else {
        panic!("ES256 gave no signature");
    };
    assert_eq!(signature.len(), 64);
    assert!(verify(Algorithm::Es256, &public, &message, &signature));
}

#[test]
fn a_changed_message_signature_or_key_verifies_nothing() {
    let message = signed(r#"{"alg":"ES256"}"#);
    let public = verifies(Algorithm::Es256, pem!("p256_public"));
    let mut signature = decoded(ES256);
    assert!(!verify(Algorithm::Es256, &public, b"another message", &signature));
    assert!(!verify(Algorithm::Es256, &public, &message, &signature[..63]));
    assert!(!verify(Algorithm::Es256, &public, &message, b""));
    assert!(!verify(Algorithm::Es256, &public, &message, &[0; 64]));
    assert!(!verify(Algorithm::EdDsa, &public, &message, &signature));
    signature[0] ^= 1;
    assert!(!verify(Algorithm::Es256, &public, &message, &signature));
}

#[test]
fn a_json_web_keys_numbers_are_the_key_of_its_pem() {
    let key = rsa_verifying_key(&decoded(MODULUS), &[1, 0, 1]);

    assert_eq!(key, verifying_key(Algorithm::Rs256, pem!("rsa_public")));
    assert_eq!(rsa_verifying_key(&[&[0], decoded(MODULUS).as_slice()].concat(), &[0, 1, 0, 1]), key);
}

#[test]
fn an_rsa_key_is_refused_for_its_size_or_its_exponent() {
    assert_eq!(signing_key(Algorithm::Rs256, pem!("rsa_1024")), None);
    assert_eq!(verifying_key(Algorithm::Rs256, pem!("rsa_1024_public")), None);
    for exponent in [[].as_slice(), &[0], &[1], &[1, 0, 0], &[1, 0, 0, 0, 0, 1]] {
        assert_eq!(rsa_verifying_key(&decoded(MODULUS), exponent), None, "{exponent:?}");
    }
    assert_eq!(rsa_verifying_key(&[], &[1, 0, 1]), None);
    assert_eq!(rsa_verifying_key(&[0xff; 1025], &[1, 0, 1]), None);
}

#[test]
fn a_key_is_read_for_its_own_algorithm_alone() {
    let algorithms = [Algorithm::Rs256, Algorithm::Es256, Algorithm::EdDsa];
    let keys = [
        (pem!("rsa").as_slice(), pem!("rsa_public").as_slice()),
        (pem!("p256"), pem!("p256_public")),
        (pem!("ed25519"), pem!("ed25519_public")),
    ];
    for (place, (private, public)) in keys.into_iter().enumerate() {
        for (at, algorithm) in algorithms.into_iter().enumerate() {
            assert_eq!(signing_key(algorithm, private).is_some(), at == place, "{algorithm:?} {place}");
            assert_eq!(verifying_key(algorithm, public).is_some(), at == place, "{algorithm:?} {place}");
            assert_eq!(signing_key(algorithm, public), None);
            assert_eq!(verifying_key(algorithm, private), None);
        }
    }
    assert_eq!(verifying_key(Algorithm::Es256, pem!("p384_public")), None);
    assert_eq!(signing_key(Algorithm::Es256, pem!("p256_sec1")), None);
}

#[test]
fn text_that_is_no_whole_pem_is_refused() {
    let whole = pem!("ed25519_public").as_slice();
    for end in 0..whole.len() - 2 {
        assert_eq!(verifying_key(Algorithm::EdDsa, &whole[..end]), None, "the first {end} bytes");
    }
    let text = String::from_utf8_lossy(whole);
    assert!(verifying_key(Algorithm::EdDsa, text.replace('\n', "\r\n").as_bytes()).is_some());
    assert!(verifying_key(Algorithm::EdDsa, format!("the key:\n{text}").as_bytes()).is_some());
    assert_eq!(verifying_key(Algorithm::EdDsa, text.replace("END PUBLIC", "END PRIVATE").as_bytes()), None);
    assert_eq!(verifying_key(Algorithm::EdDsa, text.replace("MCow", "M!ow").as_bytes()), None);
}

#[test]
fn only_the_three_names_are_algorithms() {
    assert_eq!(Algorithm::named(b"RS256"), Some(Algorithm::Rs256));
    for name in ["none", "HS256", "rs256", "RS384", ""] {
        assert_eq!(Algorithm::named(name.as_bytes()), None, "{name}");
    }
}
