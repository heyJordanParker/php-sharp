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
    90, 207, 10004, 10006, 10016, 10018, 10022, 10026, 10062, 10065, 10077, 10083, 10086, 10087, 10088, 10089, 10097,
    10135, 10147, 10162, 10175, 10176, 10177, 10179, 10186, 10191, 10192, 10204, 10205, 10206, 10211, 10217, 10224,
    10230, 10235, 10236, 10238, 10246, 10247, 10251, 10252, 10253, 10254, 10255, 10256, 10257, 10258, 10259, 10260,
    10262, 10263, 10264, 10266, 10276, 10277, 10287, 10289, 10296, 10298, 10305, 10311, 10318, 10319,
];

pub(super) const NULLABLE_TEXTS: &[i64] = &[
    10005, 10007, 10017, 10036, 10063, 10102, 10134, 10173, 10174, 10190, 10220, 10221, 10222, 10223, 10231, 10279,
    10300,
];

pub(super) const LISTS: &[i64] = &[10023, 10028, 10039, 10070, 10093, 10104, 10187, 10203, 10228, 10243];

pub(super) const OFFSETS: &[i64] = &[30115, 30117, 30145, 30146, 30270];

pub(super) const PATHS: &[i64] = &[10025, 10031, 10076, 10082, 10118, 10152, 10153, 10169, 10170, 10183];

pub(super) const BLOBS: &[i64] = &[];

pub(super) const LIST_NAMES: &[(i64, &str)] = &[
    (10023, "CURLOPT_HTTPHEADER"),
    (10028, "CURLOPT_QUOTE"),
    (10039, "CURLOPT_POSTQUOTE"),
    (10070, "CURLOPT_TELNETOPTIONS"),
    (10093, "CURLOPT_PREQUOTE"),
    (10104, "CURLOPT_HTTP200ALIASES"),
    (10187, "CURLOPT_MAIL_RCPT"),
    (10203, "CURLOPT_RESOLVE"),
    (10228, "CURLOPT_PROXYHEADER"),
    (10243, "CURLOPT_CONNECT_TO"),
];

/// `curl_getinfo`'s keys in PHP's order, and each one's number, or 0 for `certinfo`.
pub(super) const INFOS: &[(&[u8], i64)] = &[
    (b"url", 1048577),
    (b"content_type", 1048594),
    (b"http_code", 2097154),
    (b"header_size", 2097163),
    (b"request_size", 2097164),
    (b"filetime", 2097166),
    (b"ssl_verify_result", 2097165),
    (b"redirect_count", 2097172),
    (b"total_time", 3145731),
    (b"namelookup_time", 3145732),
    (b"connect_time", 3145733),
    (b"pretransfer_time", 3145734),
    (b"size_upload", 3145735),
    (b"size_download", 3145736),
    (b"speed_download", 3145737),
    (b"speed_upload", 3145738),
    (b"download_content_length", 3145743),
    (b"upload_content_length", 3145744),
    (b"starttransfer_time", 3145745),
    (b"redirect_time", 3145747),
    (b"redirect_url", 1048607),
    (b"primary_ip", 1048608),
    (b"certinfo", 0),
    (b"primary_port", 2097192),
    (b"local_ip", 1048617),
    (b"local_port", 2097194),
    (b"http_version", 2097198),
    (b"protocol", 2097200),
    (b"ssl_verifyresult", 2097199),
    (b"scheme", 1048625),
    (b"appconnect_time_us", 6291512),
    (b"queue_time_us", 6291521),
    (b"connect_time_us", 6291508),
    (b"namelookup_time_us", 6291507),
    (b"pretransfer_time_us", 6291509),
    (b"redirect_time_us", 6291511),
    (b"starttransfer_time_us", 6291510),
    (b"posttransfer_time_us", 6291523),
    (b"total_time_us", 6291506),
    (b"effective_method", 1048634),
    (b"capath", 1048638),
    (b"cainfo", 1048637),
    (b"used_proxy", 2097218),
    (b"conn_id", 6291520),
];
