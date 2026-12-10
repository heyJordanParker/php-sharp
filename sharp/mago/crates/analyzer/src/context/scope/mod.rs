use mago_word::Word;

pub mod case_scope;
pub mod conditional_scope;
pub mod control_action;
pub mod finally_scope;
pub mod if_scope;
pub mod loop_scope;

#[inline]
pub fn var_has_root(var_id: Word, root_var_id: Word) -> bool {
    if var_id == root_var_id {
        return true;
    }

    let var_bytes = var_id.as_bytes();
    let root_bytes = root_var_id.as_bytes();
    if !var_bytes.starts_with(root_bytes) {
        return false;
    }

    let after_root = &var_bytes[root_bytes.len()..];
    after_root.starts_with(b"->") || after_root.starts_with(b"::") || after_root.starts_with(b"[")
}

#[inline]
pub fn var_references_dynamic(var_id: Word, referenced_var_id: Word) -> bool {
    let var_bytes = var_id.as_bytes();
    let ref_bytes = referenced_var_id.as_bytes();

    let mut start = 1;
    while start <= var_bytes.len() {
        let Some(pos) = memchr::memmem::find(&var_bytes[start..], ref_bytes) else {
            return false;
        };
        let end = start + pos + ref_bytes.len();
        if end == var_bytes.len() || (!var_bytes[end].is_ascii_alphanumeric() && var_bytes[end] != b'_') {
            return true;
        }

        start += pos + 1;
    }

    false
}
