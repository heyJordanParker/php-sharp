use sharp_runtime::ini::error_reporting;
use sharp_runtime::ini::extension_loaded;
use sharp_runtime::ini::ini_get;
use sharp_runtime::ini::ini_restore;
use sharp_runtime::ini::ini_set;

#[test]
fn a_setting_holds_phps_default_until_it_is_set() {
    assert_eq!(ini_get(b"memory_limit"), Some(b"128M".to_vec()));
    assert_eq!(ini_set(b"memory_limit", b"1G"), Some(b"128M".to_vec()));
    assert_eq!(ini_get(b"memory_limit"), Some(b"1G".to_vec()));
    ini_restore(b"memory_limit");
    assert_eq!(ini_get(b"memory_limit"), Some(b"128M".to_vec()));
    assert_eq!(ini_get(b"no.such"), None);
    assert_eq!(ini_set(b"allow_url_fopen", b"0"), None);
}

#[test]
fn error_reporting_is_its_setting() {
    assert_eq!(error_reporting(None), 30719);
    assert_eq!(error_reporting(Some(0)), 30719);
    assert_eq!(ini_get(b"error_reporting"), Some(b"0".to_vec()));
    assert_eq!(error_reporting(None), 0);
}

#[test]
fn an_extension_is_loaded_once_each_of_its_functions_is_here() {
    assert!(extension_loaded(b"CType"));
    assert!(!extension_loaded(b"mbstring"));
}
