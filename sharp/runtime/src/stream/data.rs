//! main/streams/memory.c's `data:` wrapper, of RFC 2397.

use crate::base64;
use crate::mixed::Mixed;
use crate::url;

/// What a `data:` address holds.
pub(crate) struct Data {
    pub bytes: Vec<u8>,
    /// What `stream_get_meta_data` tells of the address, before what it tells of any stream.
    pub told: Vec<(Vec<u8>, Mixed)>,
}

/// What the path holds, or why it is refused, or `None` where it is no `data:` address.
pub(crate) fn decoded(path: &[u8]) -> Option<Result<Data, &'static str>> {
    let rest = path.strip_prefix(b"data:")?;

    Some(parsed(rest.strip_prefix(b"//").unwrap_or(rest)))
}

fn parsed(path: &[u8]) -> Result<Data, &'static str> {
    let Some(comma) = path.iter().position(|&byte| byte == b',') else {
        return Err("rfc2397: no comma in URL");
    };
    let (meta, payload) = (&path[..comma], &path[comma + 1..]);
    let (mut told, base64) = media(meta)?;
    told.push((b"base64".to_vec(), Mixed::Bool(base64)));
    let bytes = if base64 {
        base64::base64_decode(payload).ok_or("rfc2397: unable to decode")?
    } else {
        url::rawurldecode(payload)
    };

    Ok(Data { bytes, told })
}

type Told = Vec<(Vec<u8>, Mixed)>;

/// The media type and its parameters, and whether the payload is in base64.
fn media(meta: &[u8]) -> Result<(Told, bool), &'static str> {
    let mut told = Told::new();
    if meta.is_empty() {
        return Ok((told, false));
    }
    let semicolon = meta.iter().position(|&byte| byte == b';');
    let slash = meta.iter().position(|&byte| byte == b'/');
    let named = |name: &[u8], value: &[u8]| (name.to_vec(), Mixed::text(value));
    let mut rest = match (semicolon, slash) {
        (None, None) => return Err("rfc2397: illegal media type"),
        (None, Some(_)) => {
            told.push(named(b"mediatype", meta));
            &meta[meta.len()..]
        }
        (Some(semicolon), Some(slash)) if slash < semicolon => {
            told.push(named(b"mediatype", &meta[..semicolon]));
            &meta[semicolon..]
        }
        _ if meta == b";base64" => meta,
        _ => return Err("rfc2397: illegal media type"),
    };
    let mut base64 = false;
    while let Some(parameter) = rest.strip_prefix(b";") {
        let equals = parameter.iter().position(|&byte| byte == b'=');
        let end = parameter.iter().position(|&byte| byte == b';');
        match equals {
            Some(equals) if end.is_none_or(|end| equals < end) => {
                let end = end.unwrap_or(parameter.len());
                let name = &parameter[..equals];
                if name != b"mediatype" {
                    told.push(named(name, &parameter[equals + 1..end]));
                }
                rest = &parameter[end..];
            }
            _ => {
                if parameter != b"base64" {
                    return Err("rfc2397: illegal parameter");
                }
                base64 = true;
                rest = &parameter[parameter.len()..];
            }
        }
    }
    if !rest.is_empty() {
        return Err("rfc2397: illegal URL");
    }

    Ok((told, base64))
}
