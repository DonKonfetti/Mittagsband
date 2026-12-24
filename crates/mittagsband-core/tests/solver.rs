use mittagsband_core::solver::*;
use std::io::{Cursor, Write};
fn archive(zip: bool, files: &[(&str, &str)]) -> Vec<u8> {
    if zip {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(content.as_bytes()).unwrap()
        }
        z.finish().unwrap().into_inner()
    } else {
        let g = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let mut t = tar::Builder::new(g);
        for (name, content) in files {
            let mut h = tar::Header::new_gnu();
            h.set_size(content.len() as u64);
            h.set_mode(0o755);
            h.set_cksum();
            t.append_data(&mut h, *name, content.as_bytes()).unwrap()
        }
        t.into_inner().unwrap().finish().unwrap()
    }
}
#[test]
fn all_platform_archives_and_invalid_entries() {
    for (name, program, zip) in [
        ("linux.tar.gz", "highs", false),
        ("darwin.tar.gz", "highs", false),
        ("windows.zip", "highs.exe", true),
    ] {
        let program_path = format!("bin/{program}");
        let a = archive(
            zip,
            &[
                (&program_path, "synthetic program"),
                ("share/LICENSE.txt", "license text"),
                ("share/COPYING", "copying text"),
                ("other/unrelated.txt", "ignored file"),
            ],
        );
        let (p, n) = unpack(&a, name, program).unwrap();
        assert_eq!(p, b"synthetic program");
        let n = String::from_utf8(n).unwrap();
        assert!(n.contains("license text") && n.contains("copying text"));
        assert!(!n.contains("ignored file"));
        let a = archive(zip, &[("share/LICENSE.txt", "notice")]);
        assert!(unpack(&a, name, program).is_err());
        let b = format!("a/{program}");
        let c = format!("b/{program}");
        let a = archive(zip, &[(&b, "first"), (&c, "second")]);
        assert!(unpack(&a, name, program).is_err());
        assert!(unpack(b"invalid archive", name, program).is_err())
    }
}
#[test]
fn manifests_pin_supported_version_and_checksums() {
    assert_eq!(VERSION, "1.15.1");
    for platform in ["linux-amd64", "windows-amd64", "darwin-arm64"] {
        let m = manifest(platform).unwrap();
        assert!(m.archive.contains(VERSION));
        assert_eq!(m.archive_sha256.len(), 64);
        assert_eq!(m.executable_sha256.len(), 64)
    }
    assert!(manifest("linux-armv7").is_err())
}
