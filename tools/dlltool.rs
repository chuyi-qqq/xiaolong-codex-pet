//! Convert rustc's Windows GNU import-definition requests to LLVM Lib.
//! Build with XL_RUST_LLD pointing to the toolchain's absolute rust-lld.exe path.
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;

fn main() -> io::Result<()> {
    let args: Vec<_> = env::args_os().collect();
    let value = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| &pair[1])
            .ok_or_else(|| io::Error::other(format!("missing dlltool argument {flag}")))
    };
    if value("-m")? != "i386:x86-64" {
        return Err(io::Error::other("only x86_64-pc-windows-gnu is supported"));
    }
    let lld = Path::new(env!("XL_RUST_LLD"));
    if !lld.is_absolute() {
        return Err(io::Error::other("XL_RUST_LLD must be an absolute path"));
    }
    let input = Path::new(value("-d")?);
    let dll = value("-D")?.to_string_lossy();
    let content = fs::read_to_string(input)?;
    let def = if content
        .lines()
        .any(|s| s.trim_start().starts_with("LIBRARY"))
    {
        input.to_owned()
    } else {
        // LLVM Lib obtains the DLL name from the definition, unlike GNU's -D.
        let temp = input.with_extension("lld.def");
        let mut file = fs::File::create_new(&temp)?;
        writeln!(file, "LIBRARY {dll}\n{content}")?;
        temp
    };
    let mut definition = OsString::from("/def:");
    definition.push(def);
    let mut output = OsString::from("/out:");
    output.push(value("-l")?);
    let status = Command::new(lld)
        .args(["-flavor", "link", "/lib", "/machine:x64"])
        .arg(definition)
        .arg(output)
        .status()?;
    if !status.success() {
        return Err(io::Error::other(format!("LLVM Lib failed ({status})")));
    }
    Ok(())
}
