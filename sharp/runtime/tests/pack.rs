use sharp_runtime::Scalar;
use sharp_runtime::mixed::Mixed;
use sharp_runtime::pack::Refused;
use sharp_runtime::pack::pack;
use sharp_runtime::pack::unpack;

#[test]
fn pack_writes_each_code_in_its_byte_order() {
    let mut warnings = Vec::new();
    let mut warn = |warning: &str| warnings.push(warning.to_owned());
    let bytes = [Scalar::Int(65), Scalar::Int(322), Scalar::Int(-1)];

    assert_eq!(pack(b"C*", &bytes, &mut warn), Ok(vec![65, 66, 255]));
    assert_eq!(pack(b"N", &[Scalar::Int(258)], &mut warn), Ok(vec![0, 0, 1, 2]));
    assert_eq!(pack(b"J", &[Scalar::Int(2)], &mut warn), Ok(vec![0, 0, 0, 0, 0, 0, 0, 2]));
    assert_eq!(pack(b"P", &[Scalar::Int(2)], &mut warn), Ok(vec![2, 0, 0, 0, 0, 0, 0, 0]));
    assert_eq!(pack(b"e", &[Scalar::Float(1.0)], &mut warn), Ok(vec![0, 0, 0, 0, 0, 0, 240, 63]));
    assert_eq!(pack(b"N2", &[Scalar::Int(1)], &mut warn), Err(Refused("Type N: too few arguments".to_owned())));
    assert_eq!(pack(b"C", &[Scalar::Int(1), Scalar::Int(2)], &mut warn), Ok(vec![1]));
    assert_eq!(warnings, ["pack(): 1 arguments unused"]);
}

#[test]
fn unpack_reads_each_code_from_an_offset() {
    let data = [0, 0, 1, 2, 255, 255, 255, 255, 9];
    let mut warnings = Vec::new();
    let mut warn = |warning: &str| warnings.push(warning.to_owned());

    let mut values = |format: &[u8], data: &[u8], offset| {
        let Some(found) = unpack(format, data, offset, &mut warn).ok().flatten() else {
            panic!("unpack() gave no values");
        };

        let int = |value| if let Mixed::Int(value) = value { value } else { i64::MIN };

        found.iter().map(|(_, value)| int(value)).collect::<Vec<_>>()
    };
    assert_eq!(values(b"N", &data, 0), [258]);
    assert_eq!(values(b"N2", &data, 0), [258, 0xFFFF_FFFF]);
    assert_eq!(values(b"C*", &data, 7), [255, 9]);
    assert_eq!(values(b"J", &data, 0), [0x0000_0102_FFFF_FFFF]);
    assert_eq!(values(b"P", &data[1..], 0), [0x09FF_FFFF_FF02_0100]);
    assert!(matches!(unpack(b"N", &data, 8, &mut warn), Ok(None)));
    let outside = "unpack(): Argument #3 ($offset) must be contained in argument #2 ($data)";
    assert!(matches!(unpack(b"N", &data, 10, &mut warn), Err(Refused(why)) if why == outside));
    assert_eq!(warnings, ["unpack(): Type N: not enough input values, need 4 values but only 1 was provided"]);
}
