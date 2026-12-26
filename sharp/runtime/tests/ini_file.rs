use sharp_runtime::ini_file::Mode;
use sharp_runtime::ini_file::parse;
use sharp_runtime::mixed::Array;
use sharp_runtime::mixed::Mixed;

fn written(array: &Array) -> String {
    String::from_utf8_lossy(&sharp_runtime::var::var_export(&Mixed::Array(array.clone()), true).unwrap_or_default())
        .split_whitespace()
        .collect()
}

fn read(text: &[u8], sections: bool, mode: Mode) -> String {
    let parsed = parse(text, sections, mode, b"Unknown", &mut |_| {});

    parsed.map_or_else(|| "false".to_owned(), |array| written(&array))
}

fn warned(text: &[u8]) -> String {
    let mut warnings = String::new();
    parse(text, false, Mode::Normal, b"Unknown", &mut |warning| warnings.push_str(warning));

    warnings
}

#[test]
fn entries_sections_and_offsets_build_the_arrays_php_builds() {
    let text = b"a=1\n; a comment\n[s]\nb = on \nc[]=x\nc[k]='y;z'\n07[1]=\"q\\\"r\"\n";
    let sections = "array('a'=>'1','s'=>array('b'=>'1','c'=>array(0=>'x','k'=>'y;z',),'07'=>array(1=>'q\"r',),),)";
    assert_eq!(read(text, true, Mode::Normal), sections);
    let flat = "array('a'=>'1','b'=>'1','c'=>array(0=>'x','k'=>'y;z',),'07'=>array(1=>'q\"r',),)";
    assert_eq!(read(text, false, Mode::Normal), flat);
}

#[test]
fn a_typed_value_is_the_type_it_is_written_as() {
    let text = b"a=1\nb=true\nc=null\nd=1.5\ne=\"2\"\nf=off\n";
    let wanted = "array('a'=>1,'b'=>true,'c'=>NULL,'d'=>1.5,'e'=>'2','f'=>false,)";
    assert_eq!(read(text, false, Mode::Typed), wanted);
}

#[test]
fn operators_bind_alike_and_constants_and_fallbacks_are_read() {
    let text = b"a=1|2&2\nb=~0\nc=!(1|0)\nd=PHP_INT_SIZE\ne=${no_such_setting:-left}\n";
    let wanted = "array('a'=>'2','b'=>'-1','c'=>'0','d'=>'8','e'=>'left',)";
    assert_eq!(read(text, false, Mode::Normal), wanted);
}

#[test]
fn a_raw_value_is_read_as_it_is_written() {
    let text = b"a = \"x;y\" ; c\nb= 1|2\n";
    assert_eq!(read(text, false, Mode::Raw), "array('a'=>'x;y','b'=>'1|2',)");
}

#[test]
fn a_syntax_error_is_the_one_php_reports() {
    assert_eq!(warned(b"a=1\nb=2=3"), "syntax error, unexpected '=' in Unknown on line 2\n");
    assert_eq!(warned(b"a=\"${"), "syntax error, unexpected end of file, expecting TC_VARNAME in Unknown on line 1\n");
    assert_eq!(
        warned(b"a=${bb"),
        "syntax error, unexpected end of file, expecting TC_FALLBACK or '}' in Unknown on line 1\n"
    );
    assert_eq!(warned(b"a=${bb:-c"), "syntax error, unexpected end of file, expecting '}' in Unknown on line 1\n");
    assert_eq!(
        warned(b"a=\"b"),
        "syntax error, unexpected end of file, expecting TC_DOLLAR_CURLY or TC_QUOTED_STRING or '\"' in Unknown on line 1\n"
    );
    assert_eq!(warned(b"a=${b:-"), "syntax error, unexpected TC_FALLBACK, expecting TC_VARNAME in Unknown on line 1\n");
}
