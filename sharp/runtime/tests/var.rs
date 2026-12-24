use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::var::serialize;
use sharp_runtime::var::var_export;

fn nested() -> Mixed {
    let inner = Array::list([Mixed::Float(1.0), Mixed::Null]);
    Mixed::Array(Array::list([Mixed::Bool(true), Mixed::Array(inner), Mixed::text(b"a'\0")]))
}

#[test]
fn serialize_writes_phps_stored_form() {
    assert_eq!(serialize(&nested()), b"a:3:{i:0;b:1;i:1;a:2:{i:0;d:1;i:1;N;}i:2;s:3:\"a'\0\";}");
}

#[test]
fn var_export_writes_phps_code() {
    let written = "array (\n  0 => true,\n  1 => \n  array (\n    0 => 1.0,\n    1 => NULL,\n  ),\n  2 => 'a\\\'' . \"\\0\" . '',\n)";
    assert_eq!(var_export(&nested(), true), Some(written.as_bytes().to_vec()));
}
