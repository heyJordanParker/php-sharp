//! The rows of ext/hash's functions, and of `sha1` and `md5_file`.

use super::Function;
use super::Given;
use super::at;
use super::bytes;
use super::int;
use super::written;
use crate::hash;
use crate::hash::Algorithm;
use crate::hash::Setting;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::names;
use crate::string::bin2hex;
use crate::value::Key;
use crate::value::Text;

pub(super) const HASHING: &[(&str, Function)] = &[
    ("hash(string $algo, string $data, bool $binary=, array $options=)", |a| {
        let algorithm = named("hash", a, false)?;

        hashed(algorithm, &bytes(at(a, 1)), a.get(2), a.get(3))
    }),
    ("hash_file(string $algo, string $filename, bool $binary=, array $options=)", |a| {
        let algorithm = named("hash_file", a, false)?;

        match crate::file::read_for("hash_file", &bytes(at(a, 1)), &mut names::warn) {
            Some(data) => hashed(algorithm, &data, a.get(2), a.get(3)),
            None => Ok(Mixed::Bool(false)),
        }
    }),
    ("hash_hmac(string $algo, string $data, string $key, bool $binary=)", |a| {
        let algorithm = named("hash_hmac", a, true)?;
        let digest = algorithm.hmac(&bytes(at(a, 2)), &[&bytes(at(a, 1))]);

        Ok(shown(digest, a.get(3)))
    }),
    ("hash_hmac_file(string $algo, string $filename, string $key, bool $binary=)", |a| {
        let algorithm = named("hash_hmac_file", a, true)?;
        let read = crate::file::read_for("hash_hmac_file", &bytes(at(a, 1)), &mut names::warn);

        Ok(read.map_or(Mixed::Bool(false), |data| shown(algorithm.hmac(&bytes(at(a, 2)), &[&data]), a.get(3))))
    }),
    ("hash_algos()", |_| Ok(listed(|_| true))),
    ("hash_hmac_algos()", |_| Ok(listed(Algorithm::cryptographic))),
    ("hash_equals(mixed $known_string, mixed $user_string)", |a| {
        let text = |index: u8, name: &str| match at(a, usize::from(index)) {
            Mixed::String(text) => Ok(text.to_vec()),
            other => {
                let number = index + 1;
                let given = names::type_name(other);
                let why = format!("hash_equals(): Argument #{number} (${name}) must be of type string, {given} given");

                Err((b"TypeError".as_slice(), why))
            }
        };

        Ok(Mixed::Bool(hash::hash_equals(&text(0, "known_string")?, &text(1, "user_string")?)))
    }),
    (
        "hash_pbkdf2(string $algo, string $password, string $salt, int $iterations, int $length=, bool $binary=, array $options=)",
        pbkdf2,
    ),
    ("hash_hkdf(string $algo, string $key, int $length=, string $info=, string $salt=)", hkdf),
    ("sha1(string $string, bool $binary=)", |a| {
        let digest = hash::Algorithm::named(b"sha1").map(|sha1| sha1.digest(&[&bytes(at(a, 0))]));

        Ok(shown(digest.unwrap_or_default(), a.get(1)))
    }),
    ("sha1_file(string $filename, bool $binary=)", |a| Ok(file_digest("sha1_file", b"sha1", a))),
    ("md5_file(string $filename, bool $binary=)", |a| Ok(file_digest("md5_file", b"md5", a))),
];

fn shown(digest: Vec<u8>, binary: Option<&Mixed>) -> Mixed {
    written(if binary.is_some_and(Mixed::to_bool) { digest } else { bin2hex(&digest) })
}

fn refused(function: &str, argument: &str) -> (&'static [u8], String) {
    (b"ValueError", format!("{function}(): Argument {argument}"))
}

fn named(function: &str, a: &[Mixed], cryptographic: bool) -> Result<Algorithm, (&'static [u8], String)> {
    let kind = if cryptographic { "cryptographic " } else { "" };

    Algorithm::named(&bytes(at(a, 0)))
        .filter(|found| !cryptographic || found.cryptographic())
        .ok_or_else(|| refused(function, &format!("#1 ($algo) must be a valid {kind}hashing algorithm")))
}

fn hashed(algorithm: Algorithm, data: &[u8], binary: Option<&Mixed>, options: Option<&Mixed>) -> Given {
    let Some(Mixed::Array(options)) = options else {
        return Ok(shown(algorithm.digest(&[data]), binary));
    };
    let option = |name: &[u8]| options.get(&Key::Text(Text::new(name.to_vec())));
    let (seed, secret) = (option(b"seed"), option(b"secret"));
    let secret_text = secret.as_ref().map(bytes);
    let seed = seed.map(|seed| match seed {
        Mixed::Int(seed) => Setting::Int(seed),
        _ => Setting::Text(b""),
    });
    let digest = algorithm
        .digest_with(data, seed, secret_text.as_deref().map(Setting::Text))
        .map_err(|why| (b"Error".as_slice(), why))?;

    Ok(shown(digest, binary))
}

fn listed(wanted: impl Fn(Algorithm) -> bool) -> Mixed {
    let names = hash::algorithms().into_iter().filter(|&(_, algorithm)| wanted(algorithm));

    Mixed::Array(Array::list(names.map(|(name, _)| Mixed::text(name.as_bytes()))))
}

fn file_digest(function: &str, algorithm: &[u8], a: &[Mixed]) -> Mixed {
    let read = crate::file::read_for(function, &bytes(at(a, 0)), &mut names::warn);
    let digest = read.zip(Algorithm::named(algorithm)).map(|(data, found)| found.digest(&[&data]));

    digest.map_or(Mixed::Bool(false), |digest| shown(digest, a.get(1)))
}

fn pbkdf2(a: &[Mixed]) -> Given {
    let algorithm = named("hash_pbkdf2", a, true)?;
    let (iterations, length) = (int(at(a, 3)), a.get(4).map_or(0, int));
    let binary = a.get(5).is_some_and(Mixed::to_bool);
    if iterations <= 0 {
        return Err(refused("hash_pbkdf2", "#4 ($iterations) must be greater than 0"));
    }
    let Ok(length) = usize::try_from(length) else {
        return Err(refused("hash_pbkdf2", "#5 ($length) must be greater than or equal to 0"));
    };
    let size = if binary { length } else { length.div_ceil(2) };
    let derived = algorithm.pbkdf2(&bytes(at(a, 1)), &bytes(at(a, 2)), iterations, size);
    if binary {
        return Ok(written(derived));
    }
    let mut hex = bin2hex(&derived);
    if length != 0 {
        hex.truncate(length);
    }

    Ok(written(hex))
}

fn hkdf(a: &[Mixed]) -> Given {
    let algorithm = named("hash_hkdf", a, true)?;
    let key = bytes(at(a, 1));
    if key.is_empty() {
        return Err(refused("hash_hkdf", "#2 ($key) must not be empty"));
    }
    let length = a.get(2).map_or(0, int);
    let Ok(length) = usize::try_from(length) else {
        return Err(refused("hash_hkdf", "#3 ($length) must be greater than or equal to 0"));
    };
    let most = algorithm.size() * 255;
    if length > most {
        return Err(refused("hash_hkdf", &format!("#3 ($length) must be less than or equal to {most}")));
    }
    let info = a.get(3).map(bytes).unwrap_or_default();
    let salt = a.get(4).map(bytes).unwrap_or_default();

    Ok(written(algorithm.hkdf(&key, length, &info, &salt)))
}
