use super::broker::{Guard, Instance, Locator, Services};
use super::normalize;
use super::variant::Variant;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io;
use std::iter::repeat_n;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

pub fn launch(exe: &Path, args: &[OsString]) -> io::Result<()> {
    let command = build(exe, args);
    let dir = normalize(env::current_dir()?);
    let vars = environment();
    let _guard = Guard::enter()?;
    let locator = Locator::create()?;
    let services = locator.connect(r"ROOT\CIMV2")?;
    services.blanket()?;
    let config = startup(&services, &vars)?;
    let class = services.object("Win32_Process")?;
    let schema = class.method("Create")?;
    let params = schema.spawn()?;
    params.put("CommandLine", Variant::wide(&command)?)?;
    params.put("CurrentDirectory", Variant::text(dir.as_os_str())?)?;
    params.put("ProcessStartupInformation", config.variant())?;
    let output = services.exec("Win32_Process", "Create", &params)?;
    let code = output.get("ReturnValue")?.code()?;
    if code != 0 {
        return Err(io::Error::other(format!(
            "wmi Win32_Process.Create returned {code}"
        )));
    }
    Ok(())
}

fn startup(services: &Services, vars: &[Vec<u16>]) -> io::Result<Instance> {
    let class = services.object("Win32_ProcessStartup")?;
    let config = class.spawn()?;
    config.put("ShowWindow", Variant::number(0))?;
    config.put("EnvironmentVariables", Variant::array(vars)?)?;
    Ok(config)
}

fn environment() -> Vec<Vec<u16>> {
    const EQUALS: u16 = b'=' as u16;
    env::vars_os()
        .filter(|(key, _)| !key.is_empty() && !key.encode_wide().any(|ch| ch == EQUALS))
        .map(|(key, value)| {
            let mut entry: Vec<u16> = key.encode_wide().collect();
            entry.push(EQUALS);
            entry.extend(value.encode_wide());
            entry
        })
        .collect()
}

pub(super) fn build(exe: &Path, args: &[OsString]) -> Vec<u16> {
    const SPACE: u16 = b' ' as u16;
    const QUOTE: u16 = b'"' as u16;
    let mut line = Vec::new();
    let binary = normalize(exe.to_path_buf());
    line.push(QUOTE);
    line.extend(binary.as_os_str().encode_wide());
    line.push(QUOTE);
    for arg in args {
        line.push(SPACE);
        append(&mut line, arg.as_os_str());
    }
    line
}

fn append(line: &mut Vec<u16>, arg: &OsStr) {
    const SPACE: u16 = b' ' as u16;
    const TAB: u16 = b'\t' as u16;
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    let units: Vec<u16> = arg.encode_wide().collect();
    let needed = units.is_empty() || units.iter().any(|&ch| matches!(ch, SPACE | TAB | QUOTE));
    if !needed {
        line.extend_from_slice(&units);
        return;
    }
    line.push(QUOTE);
    let mut slashes = 0usize;
    for unit in units {
        match unit {
            SLASH => slashes += 1,
            QUOTE => {
                line.extend(repeat_n(SLASH, slashes * 2 + 1));
                line.push(QUOTE);
                slashes = 0;
            }
            _ => {
                line.extend(repeat_n(SLASH, slashes));
                line.push(unit);
                slashes = 0;
            }
        }
    }
    line.extend(repeat_n(SLASH, slashes * 2));
    line.push(QUOTE);
}

#[cfg(test)]
mod tests {
    use super::{build, launch};
    use std::ffi::OsString;
    use std::path::Path;

    fn render(exe: &str, args: &[&str]) -> String {
        let items: Vec<OsString> = args.iter().map(OsString::from).collect();
        String::from_utf16(&build(Path::new(exe), &items)).expect("utf16")
    }

    #[test]
    fn quoting() {
        let line = render(
            r"\\?\C:\Program Files\Hanlin\hanlin.exe",
            &[
                "--home",
                r"C:\with spaces\dir\",
                "--summary",
                r#"say "hi"\"#,
                "",
                "plain",
            ],
        );
        assert_eq!(
            line,
            r#""C:\Program Files\Hanlin\hanlin.exe" --home "C:\with spaces\dir\\" --summary "say \"hi\"\\" "" plain"#
        );
    }

    #[test]
    fn missing() {
        let err = launch(Path::new(r"C:\nonexistent-hanlin-path\missing.exe"), &[])
            .expect_err("missing executable must fail");
        assert!(err.to_string().contains("returned"), "err: {err}");
    }
}
