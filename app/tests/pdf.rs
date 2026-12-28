// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pages saved as PDF.
use std::io::Read;
use std::time::Duration;

/// All streams of the file, unpacked.
fn streams(pdf: &[u8]) -> Vec<String> {
    let find = |from: usize, what: &[u8]| pdf[from..].windows(what.len()).position(|w| w == what).map(|p| p + from);
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(a) = find(at, b"stream\n") {
        let end = find(a, b"\nendstream").unwrap();
        let mut s = Vec::new();
        flate2::read::ZlibDecoder::new(&pdf[a + 7..end]).read_to_end(&mut s).unwrap();
        out.push(String::from_utf8_lossy(&s).into_owned());
        at = end + 11;
    }
    out
}

#[test]
fn a_page_becomes_a_pdf() {
    let html = "<!DOCTYPE html><title>A: b</title><style>body{margin:0}.p{display:none;height:20px;background:#00ff00}.s{height:20px;background:#ff0000}\
        @media print{.p{display:block}.s{display:none}}</style><div class=p></div><div class=s></div><p>Zebra</p><div style='height:3000px'></div>\
        <script>let n=0;onbeforeprint=()=>{if(++n==1)document.body.insertAdjacentHTML('beforeend','<div style=\"height:9px;background:#0000ff\"></div>')}</script>";
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let (page, out) = (dir.join("print.html"), dir.join("print.pdf"));
    std::fs::write(&page, html).unwrap();
    let opts = raccoon_app::headless::Options { width: 800, height: None, timeout: Duration::from_secs(30) };
    raccoon_app::headless::pdf(&raccoon_net::fixup_input(&format!("file://{}", page.display())), &out, &opts).unwrap();
    let pdf = std::fs::read(&out).unwrap();
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.starts_with("%PDF-1.5") && text.ends_with("%%EOF\n"));
    // 3000 px and a little on pages of about 1290.
    assert!(text.contains("/Count 3 "), "pages");
    // Every object is where the table says.
    let table = text.rfind("\nxref\n").unwrap();
    let start: usize = text.lines().rev().nth(1).unwrap().parse().unwrap();
    assert!(pdf[start..].starts_with(b"xref\n"));
    for (i, l) in text[table..].lines().filter(|l| l.ends_with(" 00000 n ")).enumerate() {
        let at: usize = l[..10].parse().unwrap();
        assert!(pdf[at..].starts_with(format!("{} 0 obj\n", i + 1).as_bytes()), "object {}", i + 1);
    }
    let s = streams(&pdf).join("\n");
    assert!(s.contains("0.000 1.000 0.000 rg"), "@media print applies");
    assert!(!s.contains("1.000 0.000 0.000 rg"), "@media screen does not");
    assert_eq!(s.matches("0.000 0.000 1.000 rg").count(), 1, "beforeprint came first, once");
    for c in "Zebra".chars() {
        assert!(s.contains(&format!("> <{:04x}>", c as u32)), "{c} can be searched for");
    }
}

#[test]
fn file_names() {
    use raccoon_app::pdf::file_name;
    assert_eq!(file_name("a/b: \"c\"\n"), "a b c.pdf");
    assert_eq!(file_name("../.."), "Page.pdf");
}
