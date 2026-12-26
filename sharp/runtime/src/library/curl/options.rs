//! The options of each shape `curl_setopt` takes, as ext/curl/interface.c lists them.

pub(super) const LONGS: &[i64] = &[
    3, 13, 14, 19, 20, 21, 27, 32, 33, 34, 41, 42, 43, 44, 45, 46, 47, 48, 50, 51, 52, 53, 54, 58, 59, 61, 64, 68, 69,
    71, 74, 75, 78, 80, 81, 84, 85, 92, 96, 98, 99, 101, 105, 106, 107, 110, 111, 112, 113, 114, 119, 121, 129, 136,
    137, 138, 139, 140, 141, 150, 151, 154, 155, 156, 157, 158, 159, 160, 166, 171, 172, 178, 180, 181, 182, 188, 189,
    193, 194, 197, 210, 212, 213, 214, 215, 216, 218, 225, 226, 227, 229, 232, 233, 234, 237, 239, 242, 244, 245, 248,
    249, 250, 261, 265, 267, 268, 271, 274, 275, 278, 280, 281, 285, 286, 288, 290, 299, 306, 307, 308, 314, 315, 320,
    321, 322, 326,
];

pub(super) const TEXTS: &[i64] = &[
    90, 207, 10_004, 10_006, 10_016, 10_018, 10_022, 10_026, 10_062, 10_065, 10_077, 10_083, 10_086, 10_087, 10_088,
    10_089, 10_097, 10_135, 10_147, 10_162, 10_175, 10_176, 10_177, 10_179, 10_186, 10_191, 10_192, 10_204, 10_205,
    10_206, 10_211, 10_217, 10_224, 10_230, 10_235, 10_236, 10_238, 10_246, 10_247, 10_251, 10_252, 10_253, 10_254,
    10_255, 10_256, 10_257, 10_258, 10_259, 10_260, 10_262, 10_263, 10_264, 10_266, 10_276, 10_277, 10_287, 10_289,
    10_296, 10_298, 10_305, 10_311, 10_318, 10_319,
];

pub(super) const NULLABLE_TEXTS: &[i64] = &[
    10_005, 10_007, 10_017, 10_036, 10_063, 10_102, 10_134, 10_173, 10_174, 10_190, 10_220, 10_221, 10_222, 10_223,
    10_231, 10_279, 10_300, 10_328,
];

pub(super) const LISTS: &[i64] = &[10_023, 10_028, 10_039, 10_070, 10_093, 10_104, 10_187, 10_203, 10_228, 10_243];

pub(super) const OFFSETS: &[i64] = &[30_115, 30_117, 30_145, 30_146, 30_270];

pub(super) const PATHS: &[i64] = &[10_025, 10_031, 10_076, 10_082, 10_118, 10_152, 10_153, 10_169, 10_170, 10_183];

pub(super) const LIST_NAMES: &[(i64, &str)] = &[
    (10_023, "CURLOPT_HTTPHEADER"),
    (10_028, "CURLOPT_QUOTE"),
    (10_039, "CURLOPT_POSTQUOTE"),
    (10_070, "CURLOPT_TELNETOPTIONS"),
    (10_093, "CURLOPT_PREQUOTE"),
    (10_104, "CURLOPT_HTTP200ALIASES"),
    (10_187, "CURLOPT_MAIL_RCPT"),
    (10_203, "CURLOPT_RESOLVE"),
    (10_228, "CURLOPT_PROXYHEADER"),
    (10_243, "CURLOPT_CONNECT_TO"),
];

/// `curl_getinfo`'s keys in PHP's order, and each one's number, or 0 for `certinfo`.
pub(super) const INFOS: &[(&[u8], i64)] = &[
    (b"url", 0x0010_0001),
    (b"content_type", 0x0010_0012),
    (b"http_code", 0x0020_0002),
    (b"header_size", 0x0020_000b),
    (b"request_size", 0x0020_000c),
    (b"filetime", 0x0020_000e),
    (b"ssl_verify_result", 0x0020_000d),
    (b"redirect_count", 0x0020_0014),
    (b"total_time", 0x0030_0003),
    (b"namelookup_time", 0x0030_0004),
    (b"connect_time", 0x0030_0005),
    (b"pretransfer_time", 0x0030_0006),
    (b"size_upload", 0x0030_0007),
    (b"size_download", 0x0030_0008),
    (b"speed_download", 0x0030_0009),
    (b"speed_upload", 0x0030_000a),
    (b"download_content_length", 0x0030_000f),
    (b"upload_content_length", 0x0030_0010),
    (b"starttransfer_time", 0x0030_0011),
    (b"redirect_time", 0x0030_0013),
    (b"redirect_url", 0x0010_001f),
    (b"primary_ip", 0x0010_0020),
    (b"certinfo", 0),
    (b"primary_port", 0x0020_0028),
    (b"local_ip", 0x0010_0029),
    (b"local_port", 0x0020_002a),
    (b"http_version", 0x0020_002e),
    (b"protocol", 0x0020_0030),
    (b"ssl_verifyresult", 0x0020_002f),
    (b"scheme", 0x0010_0031),
    (b"appconnect_time_us", 0x0060_0038),
    (b"queue_time_us", 0x0060_0041),
    (b"connect_time_us", 0x0060_0034),
    (b"namelookup_time_us", 0x0060_0033),
    (b"pretransfer_time_us", 0x0060_0035),
    (b"redirect_time_us", 0x0060_0037),
    (b"starttransfer_time_us", 0x0060_0036),
    (b"posttransfer_time_us", 0x0060_0043),
    (b"total_time_us", 0x0060_0032),
    (b"effective_method", 0x0010_003a),
    (b"capath", 0x0010_003e),
    (b"cainfo", 0x0010_003d),
    (b"used_proxy", 0x0020_0042),
    (b"httpauth_used", 0x0020_0045),
    (b"proxyauth_used", 0x0020_0046),
    (b"conn_id", 0x0060_0040),
];
