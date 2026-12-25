use sharp_runtime::password;

/// PHP 8.5 answers so for these.
#[test]
fn crypt_hashes_as_php_does() {
    let hashes: [(&[u8], &[u8]); 4] = [
        (b"$1$rasmusle$", b"$1$rasmusle$rISCgZzpwk3UhDidwXvin0"),
        (b"rl", b"rl.3StKT.4T8M"),
        (b"_J9..rasm", b"_J9..rasmBYk8r9AiWNc"),
        (b"$2y$07$usesomesillystringforsalt$", b"$2y$07$usesomesillystringfore2uDLvp1Ii2e./U9C8sBjqp8I90dH6hi"),
    ];
    for (salt, hash) in hashes {
        assert_eq!(password::crypt(b"rasmuslerdorf", salt), hash, "{}", String::from_utf8_lossy(salt));
    }
    assert_eq!(password::crypt(b"x", b"*0"), b"*1");
    assert_eq!(password::crypt(b"x", b""), b"*0");
}

#[test]
fn a_password_verifies_against_its_own_bcrypt_hash() {
    let hash = password::bcrypt(b"secret", 4, &[7; 16]).unwrap_or_default();

    assert_eq!(password::bcrypt_cost(&hash), Some(4));
    assert!(password::verify(b"secret", &hash));
    assert!(!password::verify(b"Secret", &hash));
}
