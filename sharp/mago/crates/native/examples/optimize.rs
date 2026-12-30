//! Runs LLVM's passes on a file of IR that `sharp debug native --ir` wrote, to see what one of them does:
//! `optimize <file> <passes> <written>`, with the passes as LLVM's `opt --passes` takes them.

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let (Some(file), Some(passes), Some(written)) = (arguments.next(), arguments.next(), arguments.next()) else {
        return Err("usage: optimize <file> <passes> <written>".to_owned());
    };

    mago_native::llvm::optimize_ir(file.as_ref(), &passes, written.as_ref())
}
