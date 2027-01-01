<?php
function var_dump(mixed $value, mixed ...$values) {}
function var_export(mixed $value, bool $return = false) {}
function print_r(mixed $value, bool $return = false) {}
function printf(string $format, mixed ...$values) {}
function sprintf(string $format, mixed ...$values) {}
function json_encode(mixed $value, int $flags = 0, int $depth = 512) {}
function json_decode(string $json, ?bool $associative = null, int $depth = 512, int $flags = 0) {}
function json_validate(string $json, int $depth = 512, int $flags = 0) {}
function json_last_error() {}
function json_last_error_msg() {}
function serialize(mixed $value) {}
function gettype(mixed $value) {}
function get_debug_type(mixed $value) {}
function get_class(object $object = UNKNOWN) {}
function function_exists(string $function) {}
function call_user_func(callable $callback, mixed ...$args) {}
function call_user_func_array(callable $callback, array $args) {}
function array_map(?callable $callback, array $array, array ...$arrays) {}
function is_null(mixed $value) {}
function is_bool(mixed $value) {}
function is_int(mixed $value) {}
function is_integer(mixed $value) {}
function is_float(mixed $value) {}
function is_string(mixed $value) {}
function is_array(mixed $value) {}
function is_object(mixed $value) {}
function is_scalar(mixed $value) {}
function is_numeric(mixed $value) {}
function intval(mixed $value, int $base = 10) {}
function floatval(mixed $value) {}
function doubleval(mixed $value) {}
function boolval(mixed $value) {}
function strval(mixed $value) {}
function strlen(string $string) {}
function count(Countable|array $value, int $mode = 0) {}
function sizeof(Countable|array $value, int $mode = 0) {}
function str_repeat(string $string, int $times) {}
function implode(string|array $separator, ?array $array = null) {}
function join(string|array $separator, ?array $array = null) {}
function explode(string $separator, string $string, int $limit = 9223372036854775807) {}
function strtolower(string $string) {}
function strtoupper(string $string) {}
function ucfirst(string $string) {}
function ucwords(string $string, string $separators = " \t\r\n\f\v") {}
function trim(string $string, string $characters = " \n\r\t\v\0") {}
function ltrim(string $string, string $characters = " \n\r\t\v\0") {}
function rtrim(string $string, string $characters = " \n\r\t\v\0") {}
function chop(string $string, string $characters = " \n\r\t\v\0") {}
function str_contains(string $haystack, string $needle) {}
function str_starts_with(string $haystack, string $needle) {}
function str_ends_with(string $haystack, string $needle) {}
function substr(string $string, int $offset, ?int $length = null) {}
function mb_substr(string $string, int $start, ?int $length = null, ?string $encoding = null) {}
function strpos(string $haystack, string $needle, int $offset = 0) {}
function strrpos(string $haystack, string $needle, int $offset = 0) {}
function strcmp(string $string1, string $string2) {}
function strcasecmp(string $string1, string $string2) {}
function ord(string $character) {}
function chr(int $codepoint) {}
function bin2hex(string $string) {}
function acos(float $num) {}
function acosh(float $num) {}
function asin(float $num) {}
function asinh(float $num) {}
function atan(float $num) {}
function atanh(float $num) {}
function cos(float $num) {}
function cosh(float $num) {}
function deg2rad(float $num) {}
function exp(float $num) {}
function expm1(float $num) {}
function log10(float $num) {}
function log1p(float $num) {}
function rad2deg(float $num) {}
function sin(float $num) {}
function sinh(float $num) {}
function sqrt(float $num) {}
function tan(float $num) {}
function tanh(float $num) {}
function fmod(float $num1, float $num2) {}
function fpow(float $num, float $exponent) {}
function hypot(float $x, float $y) {}
function pi() {}
function decbin(int $num) {}
function decoct(int $num) {}
function dechex(int $num) {}
function crc32(string $string) {}
function md5(string $string, bool $binary = false) {}
function urlencode(string $string) {}
function rawurlencode(string $string) {}
function htmlspecialchars(string $string, int $flags = 11, ?string $encoding = null, bool $double_encode = true) {}
function array_keys(array $array, mixed $filter_value = UNKNOWN, bool $strict = false) {}
function array_values(array $array) {}
function array_reverse(array $array, bool $preserve_keys = false) {}
function array_slice(array $array, int $offset, ?int $length = null, bool $preserve_keys = false) {}
function array_flip(array $array) {}
function array_unique(array $array, int $flags = 2) {}
function array_product(array $array) {}
function array_sum(array $array) {}
function array_merge(array ...$arrays) {}
function array_combine(array $keys, array $values) {}
function array_fill(int $start_index, int $count, mixed $value) {}
function array_is_list(array $array) {}
function array_key_first(array $array) {}
function array_key_exists($key, array $array) {}
function key_exists($key, array $array) {}
function in_array(mixed $needle, array $haystack, bool $strict = false) {}
function array_search(mixed $needle, array $haystack, bool $strict = false) {}
function range(string|int|float $start, string|int|float $end, int|float $step = 1) {}
function max(mixed $value, mixed ...$values) {}
function min(mixed $value, mixed ...$values) {}
function abs(int|float $num) {}
function floor(int|float $num) {}
function ceil(int|float $num) {}
function intdiv(int $num1, int $num2) {}
function fdiv(float $num1, float $num2) {}
function pow(mixed $num, mixed $exponent) {}
function addcslashes(string $string, string $characters) {}
function array_all(array $array, callable $callback) {}
function array_any(array $array, callable $callback) {}
function array_chunk(array $array, int $length, bool $preserve_keys = false) {}
function array_count_values(array $array) {}
function array_diff(array $array, array ...$arrays) {}
function array_udiff(array $array, ...$rest) {}
function array_diff_ukey(array $array, ...$rest) {}
function array_diff_uassoc(array $array, ...$rest) {}
function array_udiff_uassoc(array $array, ...$rest) {}
function array_uintersect(array $array, ...$rest) {}
function array_intersect_ukey(array $array, ...$rest) {}
function array_intersect_uassoc(array $array, ...$rest) {}
function array_uintersect_uassoc(array $array, ...$rest) {}
function array_udiff_assoc(array $array, ...$rest) {}
function array_uintersect_assoc(array $array, ...$rest) {}
function array_change_key_case(array $array, int $case = 0) {}
function array_diff_key(array $array, array ...$arrays) {}
function array_filter(array $array, ?callable $callback = null, int $mode = 0) {}
function array_intersect(array $array, array ...$arrays) {}
function array_intersect_key(array $array, array ...$arrays) {}
function array_key_last(array $array) {}
function array_merge_recursive(array ...$arrays) {}
function array_pad(array $array, int $length, mixed $value) {}
function array_reduce(array $array, callable $callback, mixed $initial = null) {}
function array_replace(array $array, array ...$replacements) {}
function array_replace_recursive(array $array, array ...$replacements) {}
function basename(string $path, string $suffix = "") {}
function bindec(string $binary_string) {}
function chdir(string $directory) {}
function dirname(string $path, int $levels = 1) {}
function error_reporting(?int $error_level = null) {}
function file(string $filename, int $flags = 0, $context = null) {}
function file_exists(string $filename) {}
function file_get_contents(string $filename, bool $use_include_path = false, $context = null, int $offset = 0, ?int $length = null) {}
function file_put_contents(string $filename, mixed $data, int $flags = 0, $context = null) {}
function filemtime(string $filename) {}
function fileowner(string $filename) {}
function fileperms(string $filename) {}
function gc_collect_cycles() {}
function gc_disable() {}
function gc_enable() {}
function gc_enabled() {}
function gc_status() {}
function getcwd() {}
function getenv(?string $name = null, bool $local_only = false) {}
function hexdec(string $hex_string) {}
function ini_get(string $option) {}
function ini_set(string $option, string|int|float|bool|null $value) {}
function is_dir(string $filename) {}
function is_file(string $filename) {}
function is_finite(float $num) {}
function is_link(string $filename) {}
function is_nan(float $num) {}
function log(float $num, float $base = 2.718281828459045) {}
function memory_get_peak_usage(bool $real_usage = false) {}
function memory_get_usage(bool $real_usage = false) {}
function mkdir(string $directory, int $permissions = 0777, bool $recursive = false, $context = null) {}
function ob_end_clean() {}
function ob_get_clean() {}
function ob_get_contents() {}
function octdec(string $octal_string) {}
function posix_kill(int $process_id, int $signal) {}
function putenv(string $assignment) {}
function rmdir(string $directory, $context = null) {}
function str_pad(string $string, int $length, string $pad_string = " ", int $pad_type = 1) {}
function strip_tags(string $string, array|string|null $allowed_tags = null) {}
function stripos(string $haystack, string $needle, int $offset = 0) {}
function strncasecmp(string $string1, string $string2, int $length) {}
function strncmp(string $string1, string $string2, int $length) {}
function strstr(string $haystack, string $needle, bool $before_needle = false) {}
function time() {}
function unlink(string $filename, $context = null) {}
function set_error_handler(?callable $callback, int $error_levels = 30719) {}
function get_error_handler() {}
function restore_error_handler() {}
function set_exception_handler(?callable $callback) {}
function get_exception_handler() {}
function restore_exception_handler() {}
function trigger_error(string $message, int $error_level = 1024) {}
function user_error(string $message, int $error_level = 1024) {}
function unserialize(string $data, array $options = []) {}
function strrev(string $string) {}
function ob_start($callback = null, int $chunk_size = 0, int $flags = 112) {}
function assert(mixed $assertion, Throwable|string|null $description = null) {}
function spl_autoload_register(?callable $callback = null, bool $throw = true, bool $prepend = false) {}
function spl_autoload_unregister(callable $callback) {}
function spl_autoload_functions() {}
function spl_autoload_call(string $class) {}
function class_exists(string $class, bool $autoload = true) {}
function interface_exists(string $interface, bool $autoload = true) {}
function trait_exists(string $trait, bool $autoload = true) {}
function enum_exists(string $enum, bool $autoload = true) {}
function register_shutdown_function(callable $callback, mixed ...$args) {}
function fopen(string $filename, string $mode, bool $use_include_path = false, $context = null) {}
function tmpfile() {}
function is_resource(mixed $value) {}
function fclose($stream) {}
function fread($stream, int $length) {}
function fwrite($stream, string $data, ?int $length = null) {}
function fputs($stream, string $data, ?int $length = null) {}
function fprintf($stream, string $format, mixed ...$values) {}
function vfprintf($stream, string $format, array $values) {}
function fputcsv($stream, array $fields, string $separator = ",", string $enclosure = "\"", string $escape = "\\", string $eol = "\n") {}
function fgetcsv($stream, ?int $length = null, string $separator = ",", string $enclosure = "\"", string $escape = "\\") {}
function utf8_encode(string $string) {}
function utf8_decode(string $string) {}
function fgets($stream, ?int $length = null) {}
function fseek($stream, int $offset, int $whence = 0) {}
function ftell($stream) {}
function fgetc($stream) {}
function fpassthru($stream) {}
function ftruncate($stream, int $size) {}
function opendir(string $directory, $context = null) {}
function readdir($dir_handle = null) {}
function rewinddir($dir_handle = null) {}
function closedir($dir_handle = null) {}
function scandir(string $directory, int $sorting_order = 0, $context = null) {}
function feof($stream) {}
function rewind($stream) {}
function fflush($stream) {}
function stream_get_contents($stream, ?int $length = null, int $offset = -1) {}
function define(string $constant_name, mixed $value, bool $case_insensitive = false) {}
function defined(string $constant_name) {}
function constant(string $name) {}
function class_alias(string $class, string $alias, bool $autoload = true) {}
function getmypid() {}
function sys_get_temp_dir() {}
function escapeshellarg(string $arg) {}
function shell_exec(string $command) {}
function preg_grep(string $pattern, array $array, int $flags = 0) {}
function ctype_alnum(mixed $text) {}
function ctype_alpha(mixed $text) {}
function ctype_cntrl(mixed $text) {}
function ctype_digit(mixed $text) {}
function ctype_lower(mixed $text) {}
function ctype_graph(mixed $text) {}
function ctype_print(mixed $text) {}
function ctype_punct(mixed $text) {}
function ctype_space(mixed $text) {}
function ctype_upper(mixed $text) {}
function ctype_xdigit(mixed $text) {}
function gmdate(string $format, ?int $timestamp = null) {}
function preg_split(string $pattern, string $subject, int $limit = -1, int $flags = 0) {}
function preg_last_error() {}
function preg_last_error_msg() {}
function realpath(string $path) {}
function sleep(int $seconds) {}
function usleep(int $microseconds) {}
function base_convert(string $num, int $from_base, int $to_base) {}
function mt_srand(?int $seed = null, int $mode = 0) {}
function mt_rand(int $min = UNKNOWN, int $max = UNKNOWN) {}
function random_bytes(int $length) {}
function random_int(int $min, int $max) {}
function hrtime(bool $as_number = false) {}
function number_format(float $num, int $decimals = 0, ?string $decimal_separator = ".", ?string $thousands_separator = ",") {}
function wordwrap(string $string, int $width = 75, string $break = "\n", bool $cut_long_words = false) {}
function levenshtein(string $string1, string $string2, int $insertion_cost = 1, int $replacement_cost = 1, int $deletion_cost = 1) {}
function preg_quote(string $str, ?string $delimiter = null) {}
function gethostname() {}
function array_column(array $array, int|string|null $column_key, int|string|null $index_key = null) {}
function get_object_vars(object $object) {}
function get_mangled_object_vars(object $object) {}
function get_class_methods(object|string $object_or_class) {}
function property_exists($object_or_class, string $property) {}
function get_called_class() {}
function get_parent_class(object|string $object_or_class = UNKNOWN) {}
function method_exists($object_or_class, string $method) {}
function is_callable(mixed $value, bool $syntax_only = false, &$callable_name = null) {}
function ob_clean() {}
function ob_flush() {}
function ob_get_flush() {}
function pack(string $format, mixed ...$values) {}
function unpack(string $format, string $string, int $offset = 0) {}
function tempnam(string $directory, string $prefix) {}
function strtr(string $string, string|array $from, ?string $to = null) {}
function round(int|float $num, int $precision = 0, int|RoundingMode $mode = UNKNOWN) {}
function base64_encode(string $string) {}
function base64_decode(string $string, bool $strict = false) {}
function http_build_query(array|object $data, string $numeric_prefix = "", ?string $arg_separator = null, int $encoding_type = 1) {}
function array_diff_assoc(array $array, array ...$arrays) {}
function substr_replace(array|string $string, array|string $replace, array|int $offset, array|int|null $length = null) {}
function copy(string $from, string $to, $context = null) {}
function htmlentities(string $string, int $flags = 11, ?string $encoding = null, bool $double_encode = true) {}
function html_entity_decode(string $string, int $flags = 11, ?string $encoding = null) {}
function htmlspecialchars_decode(string $string, int $flags = 11) {}
function parse_url(string $url, int $component = -1) {}
function strspn(string $string, string $characters, int $offset = 0, ?int $length = null) {}
function strcspn(string $string, string $characters, int $offset = 0, ?int $length = null) {}
function substr_count(string $haystack, string $needle, int $offset = 0, ?int $length = null) {}
function strpbrk(string $string, string $characters) {}
function array_fill_keys(array $keys, mixed $value) {}
function version_compare(string $version1, string $version2, ?string $operator = null) {}
function is_writable(string $filename) {}
function is_writeable(string $filename) {}
function is_readable(string $filename) {}
function str_getcsv(string $string, string $separator = ",", string $enclosure = "\"", string $escape = "\\") {}
function urldecode(string $string) {}
function rawurldecode(string $string) {}
function atan2(float $y, float $x) {}
function is_infinite(float $num) {}
function spl_object_id(object $object) {}
function spl_object_hash(object $object) {}
function filesize(string $filename) {}
function fileinode(string $filename) {}
function filetype(string $filename) {}
function symlink(string $target, string $link) {}
function link(string $target, string $link) {}
function readlink(string $path) {}
function rename(string $from, string $to, $context = null) {}
function chmod(string $filename, int $permissions) {}
function touch(string $filename, ?int $mtime = null, ?int $atime = null) {}
function clearstatcache(bool $clear_realpath_cache = false, string $filename = "") {}
function vsprintf(string $format, array $values) {}
function vprintf(string $format, array $values) {}
function str_split(string $string, int $length = 1) {}
function addslashes(string $string) {}
function stripslashes(string $string) {}
function quotemeta(string $string) {}
function str_rot13(string $string) {}
function nl2br(string $string, bool $use_xhtml = true) {}
function substr_compare(string $haystack, string $needle, int $offset, ?int $length = null, bool $case_insensitive = false) {}
function hex2bin(string $string) {}
function stristr(string $haystack, string $needle, bool $before_needle = false) {}
function soundex(string $string) {}
function strnatcmp(string $string1, string $string2) {}
function strnatcasecmp(string $string1, string $string2) {}
function quoted_printable_encode(string $string) {}
function quoted_printable_decode(string $string) {}
function parse_ini_string(string $ini_string, bool $process_sections = false, int $scanner_mode = 0) {}
function parse_ini_file(string $filename, bool $process_sections = false, int $scanner_mode = 0) {}
function array_rand(array $array, int $num = 1) {}
function pathinfo(string $path, int $flags = 15) {}
function readfile(string $filename, bool $use_include_path = false, $context = null) {}
function glob(string $pattern, int $flags = 0) {}
function metaphone(string $string, int $max_phonemes = 0) {}
function strtok(string $string, ?string $token = null) {}
function escapeshellcmd(string $command) {}
function filegroup(string $filename) {}
function stat(string $filename) {}
function lstat(string $filename) {}
function linkinfo(string $path) {}
function disk_total_space(string $directory) {}
function disk_free_space(string $directory) {}
function diskfreespace(string $directory) {}
function crypt(string $string, string $salt) {}
function password_hash(string $password, string|int|null $algo, array $options = []) {}
function password_verify(string $password, string $hash) {}
function password_get_info(string $hash) {}
function password_needs_rehash(string $hash, string|int|null $algo, array $options = []) {}
function chunk_split(string $string, int $length = 76, string $separator = "\r\n") {}
function strrchr(string $haystack, string $needle, bool $before_needle = false) {}
function strripos(string $haystack, string $needle, int $offset = 0) {}
function array_intersect_assoc(array $array, array ...$arrays) {}
function setlocale(int $category, $locales, ...$rest) {}
function iconv(string $from_encoding, string $to_encoding, string $string) {}
function iconv_mime_decode(string $string, int $mode = 0, ?string $encoding = null) {}
function iconv_strlen(string $string, ?string $encoding = null) {}
function iconv_substr(string $string, int $offset, ?int $length = null, ?string $encoding = null) {}
function mb_strlen(string $string, ?string $encoding = null) {}
function mb_substr_count(string $haystack, string $needle, ?string $encoding = null) {}
function mb_str_split(string $string, int $length = 1, ?string $encoding = null) {}
function mb_convert_case(string $string, int $mode, ?string $encoding = null) {}
function mb_strtoupper(string $string, ?string $encoding = null) {}
function mb_strtolower(string $string, ?string $encoding = null) {}
function mb_ucfirst(string $string, ?string $encoding = null) {}
function mb_lcfirst(string $string, ?string $encoding = null) {}
function mb_str_pad(string $string, int $length, string $pad_string = " ", int $pad_type = 1, ?string $encoding = null) {}
function mb_strwidth(string $string, ?string $encoding = null) {}
function mb_strimwidth(string $string, int $start, int $width, string $trim_marker = "", ?string $encoding = null) {}
function mb_strcut(string $string, int $start, ?int $length = null, ?string $encoding = null) {}
function mb_ord(string $string, ?string $encoding = null) {}
function mb_chr(int $codepoint, ?string $encoding = null) {}
function mb_scrub(string $string, ?string $encoding = null) {}
function mb_check_encoding(array|string|null $value = null, ?string $encoding = null) {}
function mb_internal_encoding(?string $encoding = null) {}
function mb_language(?string $language = null) {}
function mb_http_output(?string $encoding = null) {}
function mb_http_input(?string $type = null) {}
function mb_encode_mimeheader(string $string, ?string $charset = null, ?string $transfer_encoding = null, string $newline = "\r\n", int $indent = 0) {}
function mb_decode_mimeheader(string $string) {}
function mb_substitute_character(string|int|null $substitute_character = null) {}
function mb_preferred_mime_name(string $encoding) {}
function mb_list_encodings() {}
function mb_encoding_aliases(string $encoding) {}
function mb_detect_encoding(string $string, array|string|null $encodings = null, bool $strict = false) {}
function mb_detect_order(array|string|null $encoding = null) {}
function mb_strpos(string $haystack, string $needle, int $offset = 0, ?string $encoding = null) {}
function mb_strrpos(string $haystack, string $needle, int $offset = 0, ?string $encoding = null) {}
function mb_stripos(string $haystack, string $needle, int $offset = 0, ?string $encoding = null) {}
function mb_strripos(string $haystack, string $needle, int $offset = 0, ?string $encoding = null) {}
function mb_strstr(string $haystack, string $needle, bool $before_needle = false, ?string $encoding = null) {}
function mb_strrchr(string $haystack, string $needle, bool $before_needle = false, ?string $encoding = null) {}
function mb_stristr(string $haystack, string $needle, bool $before_needle = false, ?string $encoding = null) {}
function mb_strrichr(string $haystack, string $needle, bool $before_needle = false, ?string $encoding = null) {}
function mb_trim(string $string, ?string $characters = null, ?string $encoding = null) {}
function mb_ltrim(string $string, ?string $characters = null, ?string $encoding = null) {}
function mb_rtrim(string $string, ?string $characters = null, ?string $encoding = null) {}
function mb_convert_encoding(array|string $string, string $to_encoding, array|string|null $from_encoding = null) {}
function iterator_to_array(iterable $iterator, bool $preserve_keys = true) {}
function iterator_count(iterable $iterator) {}
function array_walk(array|object &$array, callable $callback, mixed $arg = UNKNOWN) {}
function array_walk_recursive(array|object &$array, callable $callback, mixed $arg = UNKNOWN) {}
function phpversion(?string $extension = null) {}
function get_cfg_var(string $option) {}
function mb_encode_numericentity(string $string, array $map, ?string $encoding = null, bool $hex = false) {}
function mb_decode_numericentity(string $string, array $map, ?string $encoding = null) {}
function bcdiv(string $num1, string $num2, ?int $scale = null) {}
function bcmod(string $num1, string $num2, ?int $scale = null) {}
function bccomp(string $num1, string $num2, ?int $scale = null) {}
function bcadd(string $num1, string $num2, ?int $scale = null) {}
function bcsub(string $num1, string $num2, ?int $scale = null) {}
function bcmul(string $num1, string $num2, ?int $scale = null) {}
function bcpow(string $num, string $exponent, ?int $scale = null) {}
function bcpowmod(string $num, string $exponent, string $modulus, ?int $scale = null) {}
function bcdivmod(string $num1, string $num2, ?int $scale = null) {}
function bcsqrt(string $num, ?int $scale = null) {}
function bcfloor(string $num) {}
function bcceil(string $num) {}
function bcround(string $num, int $precision = 0, RoundingMode $mode = UNKNOWN) {}
function bcscale(?int $scale = null) {}
function is_a(mixed $object_or_class, string $class, bool $allow_string = false) {}
function is_subclass_of(mixed $object_or_class, string $class, bool $allow_string = true) {}
function class_implements($object_or_class, bool $autoload = true) {}
function class_parents($object_or_class, bool $autoload = true) {}
function class_uses($object_or_class, bool $autoload = true) {}
function extension_loaded(string $extension) {}
function ini_get_all(?string $extension = null, bool $details = true) {}
function array_find(array $array, callable $callback) {}
function array_find_key(array $array, callable $callback) {}
function microtime(bool $as_float = false) {}
function getrusage(int $mode = 0) {}
function memory_reset_peak_usage() {}
function posix_isatty($file_descriptor) {}
function inet_pton(string $ip) {}
function inet_ntop(string $ip) {}
function filter_var(mixed $value, int $filter = 516, array|int $options = 0) {}
function filter_var_array(array $array, array|int $options = 516, bool $add_empty = true) {}
function filter_list() {}
function filter_id(string $name) {}
function hash(string $algo, string $data, bool $binary = false, array $options = []) {}
function hash_file(string $algo, string $filename, bool $binary = false, array $options = []) {}
function hash_hmac(string $algo, string $data, string $key, bool $binary = false) {}
function hash_hmac_file(string $algo, string $filename, string $key, bool $binary = false) {}
function hash_init(string $algo, int $flags = 0, string $key = "", array $options = []) {}
function hash_update(HashContext $context, string $data) {}
function hash_update_file(HashContext $context, string $filename, $stream_context = null) {}
function hash_update_stream(HashContext $context, $stream, int $length = -1) {}
function hash_final(HashContext $context, bool $binary = false) {}
function hash_copy(HashContext $context) {}
function hash_algos() {}
function hash_hmac_algos() {}
function hash_equals(string $known_string, string $user_string) {}
function hash_pbkdf2(string $algo, string $password, string $salt, int $iterations, int $length = 0, bool $binary = false, array $options = []) {}
function hash_hkdf(string $algo, string $key, int $length = 0, string $info = "", string $salt = "") {}
function sha1(string $string, bool $binary = false) {}
function sha1_file(string $filename, bool $binary = false) {}
function md5_file(string $filename, bool $binary = false) {}
function curl_init(?string $url = null) {}
function curl_setopt(CurlHandle $handle, int $option, mixed $value) {}
function curl_setopt_array(CurlHandle $handle, array $options) {}
function curl_exec(CurlHandle $handle) {}
function curl_getinfo(CurlHandle $handle, ?int $option = null) {}
function curl_errno(CurlHandle $handle) {}
function curl_error(CurlHandle $handle) {}
function curl_close(CurlHandle $handle) {}
function curl_reset(CurlHandle $handle) {}
function curl_copy_handle(CurlHandle $handle) {}
function curl_strerror(int $error_code) {}
function curl_version() {}
function curl_escape(CurlHandle $handle, string $string) {}
function curl_unescape(CurlHandle $handle, string $string) {}
function openssl_x509_parse(OpenSSLCertificate|string $certificate, bool $short_names = true) {}
function current(array|object $array) {}
function key(array|object $array) {}
function array_first(array $array) {}
function array_last(array $array) {}
function is_iterable(mixed $value) {}
function is_countable(mixed $value) {}
function lcfirst(string $string) {}
function stripcslashes(string $string) {}
function count_chars(string $string, int $mode = 0) {}
function ip2long(string $ip) {}
function long2ip(int $ip) {}
function php_uname(string $mode = "a") {}
function posix_getpid() {}
function posix_getppid() {}
function posix_getuid() {}
function posix_geteuid() {}
function posix_getgid() {}
function posix_getegid() {}
function posix_getpwuid(int $user_id) {}
function stream_socket_sendto($socket, string $data, int $flags = 0, string $address = "") {}
function sys_getloadavg() {}
function gethostbynamel(string $hostname) {}
function get_include_path() {}
function ignore_user_abort(?bool $enable = null) {}
function gettimeofday(bool $as_float = false) {}
function stream_set_timeout($stream, int $seconds, int $microseconds = 0) {}
function stream_set_chunk_size($stream, int $size) {}
function opcache_get_status(bool $include_scripts = true) {}
function opcache_invalidate(string $filename, bool $force = false) {}
function opcache_is_script_cached(string $filename) {}
function is_uploaded_file(string $filename) {}
function move_uploaded_file(string $from, string $to) {}
function session_status() {}
function headers_list() {}
function gc_mem_caches() {}
function connection_aborted() {}
function connection_status() {}
function php_ini_loaded_file() {}
function php_ini_scanned_files() {}
function stream_get_line($stream, int $length, string $ending = "") {}
function umask(?int $mask = null) {}
function is_executable(string $filename) {}
function ob_get_level() {}
function ob_end_flush() {}
function timezone_identifiers_list(int $timezoneGroup = 2047, ?string $countryCode = null) {}
function openlog(string $prefix, int $flags, int $facility) {}
function syslog(int $priority, string $message) {}
function closelog() {}
function error_get_last() {}
function error_clear_last() {}
function proc_close($process) {}
function proc_terminate($process, int $signal = 15) {}
function proc_get_status($process) {}
function fstat($stream) {}
function stream_set_blocking($stream, bool $enable) {}
function stream_socket_shutdown($stream, int $mode) {}
function stream_socket_get_name($socket, bool $remote) {}
function stream_get_meta_data($stream) {}
function stream_isatty($stream) {}
function stream_is_local($stream) {}
function stream_copy_to_stream($from, $to, ?int $length = null, int $offset = 0) {}
function get_resource_type($resource) {}
function get_resource_id($resource) {}
function error_log(string $message, int $message_type = 0, ?string $destination = null, ?string $additional_headers = null) {}
function pcntl_alarm(int $seconds) {}
function pcntl_signal(int $signal, $handler, bool $restart_syscalls = true) {}
function pcntl_signal_get_handler(int $signal) {}
function pcntl_signal_dispatch() {}
function pcntl_get_last_error() {}
function pcntl_errno() {}
function posix_kill(int $process_id, int $signal) {}
function stream_context_create(?array $options = null, ?array $params = null) {}
function stream_context_get_options($stream_or_context) {}
function stream_context_get_params($context) {}
function stream_context_set_option($context, array|string $wrapper_or_options, ?string $option_name = null, mixed $value = UNKNOWN) {}
function stream_context_set_options($context, array $options) {}
function stream_context_set_params($context, array $params) {}
function stream_context_get_default(?array $options = null) {}
function stream_context_set_default(array $options) {}
function debug_backtrace(int $options = 1, int $limit = 0) {}
function debug_print_backtrace(int $options = 0, int $limit = 0) {}
function date_parse(string $datetime) {}
function date_parse_from_format(string $format, string $datetime) {}
function flush() {}
function date(string $format, ?int $timestamp = null) {}
function idate(string $format, ?int $timestamp = null) {}
function getdate(?int $timestamp = null) {}
function checkdate(int $month, int $day, int $year) {}
function strtotime(string $datetime, ?int $baseTimestamp = null) {}
function mktime(
    int $hour, ?int $minute = null, ?int $second = null,
    ?int $month = null, ?int $day = null, ?int $year = null) {}
function gmmktime(
    int $hour, ?int $minute = null, ?int $second = null,
    ?int $month = null, ?int $day = null, ?int $year = null) {}
function date_default_timezone_get() {}
function locale_get_default() {}
function timezone_name_from_abbr(string $abbr, int $utcOffset = -1, int $isDST = -1) {}
function timezone_abbreviations_list() {}
function date_default_timezone_set(string $timezoneId) {}
function reset(array|object &$array) {}
function end(array|object &$array) {}
function next(array|object &$array) {}
function prev(array|object &$array) {}
function sort(array &$array, int $flags = 0) {}
function rsort(array &$array, int $flags = 0) {}
function asort(array &$array, int $flags = 0) {}
function arsort(array &$array, int $flags = 0) {}
function ksort(array &$array, int $flags = 0) {}
function krsort(array &$array, int $flags = 0) {}
function natsort(array &$array) {}
function natcasesort(array &$array) {}
function usort(array &$array, callable $callback) {}
function uasort(array &$array, callable $callback) {}
function uksort(array &$array, callable $callback) {}
function shuffle(array &$array) {}
function array_pop(array &$array) {}
function array_push(array &$array, mixed ...$values) {}
function array_shift(array &$array) {}
function array_unshift(array &$array, mixed ...$values) {}
function array_splice(array &$array, int $offset, ?int $length = null, mixed $replacement = []) {}
function settype(mixed &$var, string $type) {}
function exec(string $command, &$output = null, &$result_code = null) {}
function stream_select(?array &$read, ?array &$write, ?array &$except, ?int $seconds, ?int $microseconds = null) {}
function proc_open(array|string $command, array $descriptor_spec, &$pipes, ?string $cwd = null, ?array $env_vars = null, ?array $options = null) {}
function system(string $command, &$result_code = null) {}
function fsockopen(string $hostname, int $port = -1, &$error_code = null, &$error_message = null, ?float $timeout = null) {}
function stream_socket_client(string $address, &$error_code = null, &$error_message = null, ?float $timeout = null, int $flags = 4, $context = null) {}
function stream_socket_server(string $address, &$error_code = null, &$error_message = null, int $flags = 12, $context = null) {}
function stream_socket_accept($socket, ?float $timeout = null, &$peer_name = null) {}
function pcntl_sigprocmask(int $mode, array $signals, &$old_signals = null) {}
function sscanf(string $string, string $format, mixed &...$vars) {}
function fscanf($stream, string $format, mixed &...$vars) {}
function flock($stream, int $operation, &$would_block = null) {}
function passthru(string $command, &$result_code = null) {}
function parse_str(string $string, &$result) {}
function mb_parse_str(string $string, &$result) {}
function str_replace(array|string $search, array|string $replace, string|array $subject, &$count = null) {}
function str_ireplace(array|string $search, array|string $replace, string|array $subject, &$count = null) {}
function preg_match(string $pattern, string $subject, &$matches = null, int $flags = 0, int $offset = 0) {}
function preg_match_all(string $pattern, string $subject, &$matches = null, int $flags = 0, int $offset = 0) {}
function preg_replace(string|array $pattern, string|array $replacement, string|array $subject, int $limit = -1, &$count = null) {}
function preg_replace_callback(string|array $pattern, callable $callback, string|array $subject, int $limit = -1, &$count = null, int $flags = 0) {}
function preg_replace_callback_array(array $pattern, string|array $subject, int $limit = -1, &$count = null, int $flags = 0) {}
