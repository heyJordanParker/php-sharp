//! PHP's settings, each at the default PHP 8.5 gives it with no php.ini.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::LazyLock;

use crate::Warn;
use crate::hook::Hook;
use crate::mixed::Array;
use crate::mixed::Mixed;
use crate::number;
use crate::number::intval;
use crate::value::Key;
use crate::value::Text;

const E_ALL: i64 = 30719;
const USER: u8 = 1;
const COMPLETE_EXTENSIONS: [&[u8]; 1] = [b"ctype"];

/// Each setting's name, value and access, in PHP's order: by name, whatever its case.
const DEFAULTS: [(&str, Option<&str>, u8); 246] = [
    ("allow_url_fopen", Some("1"), 4),
    ("allow_url_include", Some("0"), 4),
    ("arg_separator.input", Some("&"), 6),
    ("arg_separator.output", Some("&"), 7),
    ("assert.active", Some("1"), 7),
    ("assert.bail", Some("0"), 7),
    ("assert.callback", None, 7),
    ("assert.exception", Some("1"), 7),
    ("assert.warning", Some("1"), 7),
    ("auto_append_file", None, 6),
    ("auto_detect_line_endings", Some("0"), 7),
    ("auto_globals_jit", Some("1"), 6),
    ("auto_prepend_file", None, 6),
    ("bcmath.scale", Some("0"), 7),
    ("browscap", None, 4),
    ("cli.pager", Some(""), 7),
    ("cli.prompt", Some("\\b \\> "), 7),
    ("curl.cainfo", Some(""), 4),
    ("date.default_latitude", Some("31.7667"), 7),
    ("date.default_longitude", Some("35.2333"), 7),
    ("date.sunrise_zenith", Some("90.833333"), 7),
    ("date.sunset_zenith", Some("90.833333"), 7),
    ("date.timezone", Some("UTC"), 7),
    ("default_charset", Some("UTF-8"), 7),
    ("default_mimetype", Some("text/html"), 7),
    ("default_socket_timeout", Some("60"), 7),
    ("disable_functions", Some(""), 4),
    ("display_errors", Some("1"), 7),
    ("display_startup_errors", Some("1"), 7),
    ("doc_root", None, 4),
    ("docref_ext", Some(""), 7),
    ("docref_root", Some(""), 7),
    ("enable_dl", Some("1"), 4),
    ("enable_post_data_reading", Some("1"), 6),
    ("error_append_string", None, 7),
    ("error_log", None, 7),
    ("error_log_mode", Some("0644"), 7),
    ("error_prepend_string", None, 7),
    ("error_reporting", None, 7),
    ("expose_php", Some("1"), 4),
    ("extension_dir", Some("/usr/local/lib/php/extensions/no-debug-non-zts-20250925"), 4),
    ("fatal_error_backtraces", Some("1"), 7),
    ("fiber.stack_size", None, 7),
    ("file_uploads", Some("1"), 4),
    ("filter.default", Some("unsafe_raw"), 6),
    ("filter.default_flags", None, 6),
    ("from", None, 7),
    ("hard_timeout", Some("2"), 4),
    ("highlight.comment", Some("#FF8000"), 7),
    ("highlight.default", Some("#0000BB"), 7),
    ("highlight.html", Some("#000000"), 7),
    ("highlight.keyword", Some("#007700"), 7),
    ("highlight.string", Some("#DD0000"), 7),
    ("html_errors", Some("0"), 7),
    ("iconv.input_encoding", Some(""), 7),
    ("iconv.internal_encoding", Some(""), 7),
    ("iconv.output_encoding", Some(""), 7),
    ("ignore_repeated_errors", Some("0"), 7),
    ("ignore_repeated_source", Some("0"), 7),
    ("ignore_user_abort", Some("0"), 7),
    ("implicit_flush", Some("1"), 7),
    ("include_path", Some(".:/usr/local/lib/php"), 7),
    ("input_encoding", None, 7),
    ("internal_encoding", None, 7),
    ("log_errors", Some("0"), 7),
    ("mail.add_x_header", Some("0"), 6),
    ("mail.cr_lf_mode", Some("crlf"), 6),
    ("mail.force_extra_parameters", None, 6),
    ("mail.log", None, 6),
    ("mail.mixed_lf_and_crlf", Some("0"), 6),
    ("max_execution_time", Some("0"), 7),
    ("max_file_uploads", Some("20"), 6),
    ("max_input_nesting_level", Some("64"), 6),
    ("max_input_time", Some("-1"), 6),
    ("max_input_vars", Some("1000"), 6),
    ("max_memory_limit", Some("-1"), 4),
    ("max_multipart_body_parts", Some("-1"), 6),
    ("mbstring.detect_order", None, 7),
    ("mbstring.encoding_translation", Some("0"), 6),
    ("mbstring.http_input", None, 7),
    ("mbstring.http_output", None, 7),
    ("mbstring.http_output_conv_mimetypes", Some("^(text/|application/xhtml\\+xml)"), 7),
    ("mbstring.internal_encoding", None, 7),
    ("mbstring.language", Some("neutral"), 7),
    ("mbstring.regex_retry_limit", Some("1000000"), 7),
    ("mbstring.regex_stack_limit", Some("100000"), 7),
    ("mbstring.strict_detection", Some("0"), 7),
    ("mbstring.substitute_character", None, 7),
    ("memory_hard_limit_percent", None, 7),
    ("memory_limit", Some("128M"), 7),
    ("mysqlnd.collect_memory_statistics", Some("0"), 4),
    ("mysqlnd.collect_statistics", Some("1"), 7),
    ("mysqlnd.debug", None, 4),
    ("mysqlnd.log_mask", Some("0"), 7),
    ("mysqlnd.mempool_default_size", Some("16000"), 7),
    ("mysqlnd.net_cmd_buffer_size", Some("4096"), 7),
    ("mysqlnd.net_read_buffer_size", Some("32768"), 7),
    ("mysqlnd.net_read_timeout", Some("86400"), 7),
    ("mysqlnd.sha256_server_public_key", None, 2),
    ("mysqlnd.trace_alloc", None, 4),
    ("opcache.blacklist_filename", Some(""), 4),
    ("opcache.dups_fix", Some("0"), 7),
    ("opcache.enable", Some("1"), 7),
    ("opcache.enable_cli", Some("0"), 4),
    ("opcache.enable_file_override", Some("0"), 4),
    ("opcache.error_log", Some(""), 4),
    ("opcache.file_cache", None, 4),
    ("opcache.file_cache_consistency_checks", Some("1"), 4),
    ("opcache.file_cache_only", Some("0"), 4),
    ("opcache.file_cache_read_only", Some("0"), 4),
    ("opcache.file_update_protection", Some("2"), 7),
    ("opcache.force_restart_timeout", Some("180"), 4),
    ("opcache.huge_code_pages", Some("0"), 4),
    ("opcache.interned_strings_buffer", Some("8"), 4),
    ("opcache.jit", Some("disable"), 7),
    ("opcache.jit_bisect_limit", Some("0"), 7),
    ("opcache.jit_blacklist_root_trace", Some("16"), 7),
    ("opcache.jit_blacklist_side_trace", Some("8"), 7),
    ("opcache.jit_buffer_size", Some("64M"), 4),
    ("opcache.jit_debug", Some("0"), 7),
    ("opcache.jit_hot_func", Some("127"), 4),
    ("opcache.jit_hot_loop", Some("61"), 4),
    ("opcache.jit_hot_return", Some("8"), 4),
    ("opcache.jit_hot_side_exit", Some("8"), 7),
    ("opcache.jit_max_exit_counters", Some("8192"), 4),
    ("opcache.jit_max_loop_unrolls", Some("8"), 7),
    ("opcache.jit_max_polymorphic_calls", Some("2"), 7),
    ("opcache.jit_max_recursive_calls", Some("2"), 7),
    ("opcache.jit_max_recursive_returns", Some("2"), 7),
    ("opcache.jit_max_root_traces", Some("1024"), 4),
    ("opcache.jit_max_side_traces", Some("128"), 4),
    ("opcache.jit_max_trace_length", Some("1024"), 7),
    ("opcache.jit_prof_threshold", Some("0.005"), 7),
    ("opcache.lockfile_path", Some("/tmp"), 4),
    ("opcache.log_verbosity_level", Some("1"), 4),
    ("opcache.max_accelerated_files", Some("10000"), 4),
    ("opcache.max_file_size", Some("0"), 4),
    ("opcache.max_wasted_percentage", Some("5"), 4),
    ("opcache.memory_consumption", Some("128"), 4),
    ("opcache.opt_debug_level", Some("0"), 4),
    ("opcache.optimization_level", Some("0x7FFEBFFF"), 4),
    ("opcache.preferred_memory_model", Some(""), 4),
    ("opcache.preload", Some(""), 4),
    ("opcache.preload_user", Some(""), 4),
    ("opcache.protect_memory", Some("0"), 4),
    ("opcache.record_warnings", Some("0"), 4),
    ("opcache.restrict_api", Some(""), 4),
    ("opcache.revalidate_freq", Some("2"), 7),
    ("opcache.revalidate_path", Some("0"), 7),
    ("opcache.save_comments", Some("1"), 4),
    ("opcache.use_cwd", Some("1"), 4),
    ("opcache.validate_permission", Some("0"), 4),
    ("opcache.validate_root", Some("0"), 4),
    ("opcache.validate_timestamps", Some("1"), 7),
    ("open_basedir", None, 7),
    ("openssl.cafile", None, 2),
    ("openssl.capath", None, 2),
    ("openssl.libctx", Some("custom"), 2),
    ("output_buffering", Some("0"), 6),
    ("output_encoding", None, 7),
    ("output_handler", None, 6),
    ("pcre.backtrack_limit", Some("1000000"), 7),
    ("pcre.jit", Some("1"), 7),
    ("pcre.recursion_limit", Some("100000"), 7),
    ("phar.cache_list", Some(""), 4),
    ("phar.readonly", Some("1"), 7),
    ("phar.require_hash", Some("1"), 7),
    ("post_max_size", Some("8M"), 6),
    ("precision", Some("14"), 7),
    ("realpath_cache_size", Some("4096K"), 4),
    ("realpath_cache_ttl", Some("120"), 4),
    ("register_argc_argv", Some("0"), 6),
    ("report_memleaks", Some("1"), 7),
    ("report_zend_debug", Some("0"), 7),
    ("request_order", None, 6),
    ("sendmail_from", None, 7),
    ("sendmail_path", Some("/usr/sbin/sendmail -t -i"), 4),
    ("serialize_precision", Some("-1"), 7),
    ("session.auto_start", Some("0"), 2),
    ("session.cache_expire", Some("180"), 7),
    ("session.cache_limiter", Some("nocache"), 7),
    ("session.cookie_domain", Some(""), 7),
    ("session.cookie_httponly", Some("0"), 7),
    ("session.cookie_lifetime", Some("0"), 7),
    ("session.cookie_partitioned", Some("0"), 7),
    ("session.cookie_path", Some("/"), 7),
    ("session.cookie_samesite", Some(""), 7),
    ("session.cookie_secure", Some("0"), 7),
    ("session.gc_divisor", Some("100"), 7),
    ("session.gc_maxlifetime", Some("1440"), 7),
    ("session.gc_probability", Some("1"), 7),
    ("session.lazy_write", Some("1"), 7),
    ("session.name", Some("PHPSESSID"), 7),
    ("session.referer_check", Some(""), 7),
    ("session.save_handler", Some("files"), 7),
    ("session.save_path", Some(""), 7),
    ("session.serialize_handler", Some("php"), 7),
    ("session.sid_bits_per_character", Some("4"), 7),
    ("session.sid_length", Some("32"), 7),
    ("session.trans_sid_hosts", Some(""), 7),
    ("session.trans_sid_tags", Some("a=href,area=href,frame=src,form="), 7),
    ("session.upload_progress.cleanup", Some("1"), 2),
    ("session.upload_progress.enabled", Some("0"), 2),
    ("session.upload_progress.freq", Some("1%"), 2),
    ("session.upload_progress.min_freq", Some("1"), 2),
    ("session.upload_progress.name", Some("PHP_SESSION_UPLOAD_PROGRESS"), 2),
    ("session.upload_progress.prefix", Some("upload_progress_"), 2),
    ("session.use_cookies", Some("1"), 7),
    ("session.use_only_cookies", Some("1"), 7),
    ("session.use_strict_mode", Some("0"), 7),
    ("session.use_trans_sid", Some("0"), 7),
    ("short_open_tag", Some("1"), 6),
    ("SMTP", Some("localhost"), 7),
    ("smtp_port", Some("25"), 7),
    ("sqlite3.defensive", Some("1"), 1),
    ("sqlite3.extension_dir", None, 4),
    ("sys_temp_dir", None, 4),
    ("syslog.facility", Some("LOG_USER"), 4),
    ("syslog.filter", Some("no-ctrl"), 7),
    ("syslog.ident", Some("php"), 4),
    ("unserialize_callback_func", None, 7),
    ("unserialize_max_depth", Some("4096"), 7),
    ("upload_max_filesize", Some("2M"), 6),
    ("upload_tmp_dir", None, 4),
    ("url_rewriter.hosts", Some(""), 7),
    ("url_rewriter.tags", Some("form="), 7),
    ("user_agent", None, 7),
    ("user_dir", None, 4),
    ("user_ini.cache_ttl", Some("300"), 4),
    ("user_ini.filename", Some(".user.ini"), 4),
    ("variables_order", Some("EGPCS"), 6),
    ("xmlrpc_error_number", Some("0"), 7),
    ("xmlrpc_errors", Some("0"), 4),
    ("zend.assertions", Some("1"), 7),
    ("zend.detect_unicode", Some("1"), 7),
    ("zend.enable_gc", Some("1"), 7),
    ("zend.exception_ignore_args", Some("0"), 7),
    ("zend.exception_string_param_max_len", Some("15"), 7),
    ("zend.max_allowed_stack_size", Some("0"), 4),
    ("zend.multibyte", Some("0"), 2),
    ("zend.reserved_stack_size", Some("0"), 4),
    ("zend.script_encoding", None, 7),
    ("zend.signal_check", Some("0"), 4),
    ("zlib.output_compression", Some("0"), 7),
    ("zlib.output_compression_level", Some("-1"), 7),
    ("zlib.output_handler", Some(""), 7),
];

thread_local! {
    static CHANGED: RefCell<BTreeMap<&'static str, Vec<u8>>> = const { RefCell::new(BTreeMap::new()) };
}

/// The level of errors a setting that changed says.
static REPORTED: Hook<fn() -> i64> = Hook::new();

fn change(name: &'static str, value: Vec<u8>) {
    REPORTED.set(changed_level);
    CHANGED.with_borrow_mut(|changed| changed.insert(name, value));
}

fn changed_level() -> i64 {
    CHANGED.with_borrow(|changed| changed.get("error_reporting").map_or(E_ALL, |level| intval(level, 10)))
}

static PLACES: LazyLock<HashMap<&[u8], usize, foldhash::fast::RandomState>> =
    LazyLock::new(|| DEFAULTS.iter().enumerate().map(|(at, (name, _, _))| (name.as_bytes(), at)).collect());

fn setting(name: &[u8]) -> Option<(&'static str, Option<&'static str>, u8)> {
    PLACES.get(name).map(|at| DEFAULTS[*at])
}

fn current(name: &'static str, default: Option<&'static str>) -> Option<Vec<u8>> {
    CHANGED
        .with_borrow(|changed| if changed.is_empty() { None } else { changed.get(name).cloned() })
        .or_else(|| default.map(|default| default.as_bytes().to_vec()))
}

/// Drops what a function keeps of a setting that changed.
fn forget_kept(name: &str) {
    if name == "date.timezone" {
        crate::date::forget_setting_zone();
    }
    if matches!(name, "pcre.backtrack_limit" | "pcre.recursion_limit") {
        crate::pcre::set_limits();
    }
}

/// PHP's `ini_get`, `None` where it returns false.
#[must_use]
pub fn ini_get(name: &[u8]) -> Option<Vec<u8>> {
    setting(name).map(|(name, default, _)| current(name, default).unwrap_or_default())
}

/// Whether the setting takes the value: bcmath takes a scale from 0 to 2147483647 alone.
fn accepts(name: &str, value: &[u8]) -> bool {
    name != "bcmath.scale" || i32::try_from(number::intval(value, 10)).is_ok_and(|scale| scale >= 0)
}

/// PHP's `ini_set`: what the setting was, or `None` where it returns false.
#[must_use]
pub fn ini_set(name: &[u8], value: &[u8]) -> Option<Vec<u8>> {
    let (name, default, access) = setting(name)?;
    if access & USER == 0 || !accepts(name, value) {
        return None;
    }
    let was = current(name, default).unwrap_or_default();
    change(name, value.to_vec());
    forget_kept(name);

    Some(was)
}

/// PHP's `ini_restore`.
pub fn ini_restore(name: &[u8]) {
    if let Some((name, _, _)) = setting(name) {
        CHANGED.with_borrow_mut(|changed| changed.remove(name));
        forget_kept(name);
    }
}

/// PHP's `ini_get_all`, `None` where it returns false.
#[must_use]
pub fn ini_get_all(extension: Option<&[u8]>, details: bool, warn: &mut Warn<'_>) -> Option<Array> {
    let mut all = Array::new();
    if let Some(extension) = extension {
        if extension_loaded(extension) {
            return Some(all);
        }
        warn(&format!("ini_get_all(): Extension \"{}\" cannot be found", String::from_utf8_lossy(extension)));
        return None;
    }
    let key = |name: &str| Key::Text(Text::new(name.as_bytes().to_vec()));
    let value = |value: Option<Vec<u8>>| value.map_or(Mixed::Null, |value| Mixed::text(&value));
    for (name, default, access) in DEFAULTS {
        let local = value(current(name, default));
        let entry = if details {
            let mut entry = Array::new();
            entry.insert(key("global_value"), value(default.map(|default| default.as_bytes().to_vec())));
            entry.insert(key("local_value"), local);
            entry.insert(key("access"), Mixed::Int(i64::from(access)));
            Mixed::Array(entry)
        } else {
            local
        };
        all.insert(key(name), entry);
    }

    Some(all)
}

/// PHP's `error_reporting`: the level there was, which `level` replaces.
#[must_use]
pub fn error_reporting(level: Option<i64>) -> i64 {
    let was = REPORTED.get().map_or(E_ALL, |read| read());
    if let Some(level) = level.filter(|level| *level != was) {
        change("error_reporting", level.to_string().into_bytes());
    }

    was
}

/// The errors `@` leaves reported: the ones that end the program.
const FATAL: i64 = 4437;

/// Starts PHP's `@`, and gives the level to set again after it.
#[must_use]
pub fn silence() -> i64 {
    let was = error_reporting(None);
    let _ = error_reporting(Some(was & FATAL));

    was
}

/// Ends PHP's `@`, which keeps a level the silenced code itself set.
pub fn unsilence(was: i64) {
    if error_reporting(None) & !FATAL == 0 {
        let _ = error_reporting(Some(was));
    }
}

/// PHP's `extension_loaded`: whether every function of the extension has a body here.
#[must_use]
pub fn extension_loaded(name: &[u8]) -> bool {
    COMPLETE_EXTENSIONS.iter().any(|complete| complete.eq_ignore_ascii_case(name))
}
