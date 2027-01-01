//! The functions of the table that compiled code also calls with no table.

use super::Array;
use super::Mixed;
use super::Resource;
use super::at;
use super::bytes;
use super::clock;
use super::date;
#[cfg(not(target_arch = "wasm32"))]
use super::file;
use super::float;
use super::given;
use super::int;
use super::math;
use super::names;
use super::or_false;
use super::scalar;
use super::stream;
use super::streamed;
use super::string;
use super::url;
use super::value_error;
use super::written;

alone! {
    DECHEX sharp_row_dechex "dechex(int $num)" |a| Ok(written(math::dechex(int(at(a, 0)))));
    FCLOSE sharp_row_fclose "fclose($stream)" |a| {
        streamed(a, "fclose", |_| ())?;
        if let Mixed::Resource(open) = at(a, 0) {
            open.close();
        }

        Ok(Mixed::Bool(true))
    };
    FLOATVAL sharp_row_floatval "floatval(mixed $value)" |a| Ok(Mixed::Float(float(at(a, 0))));
    #[cfg(not(target_arch = "wasm32"))]
    FOPEN sharp_row_fopen "fopen(opened $filename, string $mode, bool $use_include_path=, $context=)" |a| {
        if a.get(2).is_some_and(Mixed::to_bool) {
            let why = "fopen() with the include path is not answered yet";

            return Err((b"Error", why.to_owned()));
        }
        let mut opened = stream::fopen(&bytes(at(a, 0)), &bytes(at(a, 1)), &mut names::warn);
        // A file takes no option of a context, which the stream keeps.
        if let (Some(opened), Some(Mixed::Resource(context))) = (&mut opened, given(a, 3)) {
            opened.context = Some(context.clone());
        }

        Ok(or_false(opened.map(|opened| Mixed::Resource(Resource::new(opened)))))
    };
    GMDATE sharp_row_gmdate "gmdate(string $format, ?int $timestamp=)" |a| {
        let timestamp = given(a, 1).map_or_else(clock::time, int);

        Ok(written(date::gmdate(&bytes(at(a, 0)), timestamp)))
    };
    HEXDEC sharp_row_hexdec "hexdec(string $hex_string)" |a| Ok(scalar(math::hexdec(&bytes(at(a, 0)), &mut names::warn)));
    HRTIME sharp_row_hrtime "hrtime(bool $as_number=)" |a| {
        let now = clock::hrtime();
        if a.first().is_some_and(Mixed::to_bool) {
            return Ok(Mixed::Int(now));
        }
        let parts = [now.div_euclid(1_000_000_000), now.rem_euclid(1_000_000_000)];

        Ok(Mixed::Array(Array::list(parts.into_iter().map(Mixed::Int))))
    };
    INTDIV sharp_row_intdiv "intdiv(int $num1, int $num2)" |a| {
        let divided = math::intdiv(int(at(a, 0)), int(at(a, 1)));
        divided.map(Mixed::Int).map_err(|error| match error {
            math::DivisionError::ByZero => (b"DivisionByZeroError".as_slice(), "Division by zero".to_owned()),
            _ => (b"ArithmeticError".as_slice(), "Division of PHP_INT_MIN by -1 is not an integer".to_owned()),
        })
    };
    #[cfg(not(target_arch = "wasm32"))]
    IS_DIR sharp_row_is_dir "is_dir(string $filename)" |a| Ok(Mixed::Bool(file::is_dir(&bytes(at(a, 0)))));
    #[cfg(not(target_arch = "wasm32"))]
    IS_FILE sharp_row_is_file "is_file(string $filename)" |a| Ok(Mixed::Bool(file::is_file(&bytes(at(a, 0)))));
    NUMBER_FORMAT sharp_row_number_format "number_format(float $num, int $decimals=, ?string $decimal_separator=, ?string $thousands_separator=)" |a| {
        let places = a.get(1).map_or(0, int);
        let point = given(a, 2).map_or_else(|| b".".to_vec(), bytes);
        let separator = given(a, 3).map_or_else(|| b",".to_vec(), bytes);

        Ok(written(math::number_format(float(at(a, 0)), places, &point, &separator)))
    };
    STRREV sharp_row_strrev "strrev(string $string)" |a| Ok(written(string::strrev(&bytes(at(a, 0)))));
    STRRPOS sharp_row_strrpos "strrpos(string $haystack, string $needle, int $offset=)" |a| {
        let found =
            string::strrpos(&bytes(at(a, 0)), &bytes(at(a, 1)), a.get(2).map_or(0, int)).map_err(value_error)?;
        Ok(found.map_or(Mixed::Bool(false), Mixed::Int))
    };
    #[cfg(not(target_arch = "wasm32"))]
    SYS_GET_TEMP_DIR sharp_row_sys_get_temp_dir "sys_get_temp_dir()" |_| Ok(written(file::sys_get_temp_dir()));
    TIME sharp_row_time "time()" |_| Ok(Mixed::Int(clock::time()));
    URLDECODE sharp_row_urldecode "urldecode(string $string)" |a| Ok(written(url::urldecode(&bytes(at(a, 0)))));
    URLENCODE sharp_row_urlencode "urlencode(string $string)" |a| Ok(written(url::urlencode(&bytes(at(a, 0)))));
}
