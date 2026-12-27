// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cookies and storage of sites stay in the profile, and only there.

use raccoon_app::profile::Profile;
use raccoon_app::{content, idb, settings, site_data};
use raccoon_net::Url;

#[test]
fn sites_are_remembered() {
    let dir = std::env::temp_dir().join(format!("raccoon-sites-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    settings::set_config_dir(dir.clone());
    let url = Url::parse("https://shop.example/").unwrap();
    let o = "https://shop.example";
    let reopen = |p: &Profile| {
        site_data::close();
        site_data::forget();
        assert_eq!(raccoon_net::script_cookies(&url), "");
        assert_eq!(idb::generation(o, "db"), -1.0);
        assert!(content::stored(o).is_empty());
        site_data::open(p.site_rows().unwrap());
    };

    let p = Profile::create("a", "correct horse").unwrap();
    site_data::open(p.site_rows().unwrap());
    raccoon_net::set_script_cookie(&url, "login=s3cret; Max-Age=86400; Path=/; SameSite=Strict");
    raccoon_net::set_script_cookie(&url, "visit=1");
    content::set_stored(o, [("k".to_string(), "v\u{0}é".to_string())].into());
    content::set_stored("null 1 1", [("k".to_string(), "v".to_string())].into());
    idb::save(o, "db", 3.0, "[1]".into(), vec![("s".into(), "[2]".into()), ("t".into(), "[3]".into())], vec![]).unwrap();
    idb::save(o, "gone", 1.0, "[]".into(), vec![("s".into(), "[]".into())], vec![]).unwrap();

    reopen(&p);
    // Cookies without an expiry date end with the session.
    assert_eq!(raccoon_net::script_cookies(&url), "login=s3cret");
    assert_eq!(content::stored(o)["k"], "v\u{0}é");
    assert!(content::stored("null 1 1").is_empty());
    assert_eq!(idb::load(o, "db").unwrap(), r#"{"version":3,"generation":0,"meta":[1],"stores":{"s":[2],"t":[3]}}"#);
    idb::delete(o, "gone").unwrap();
    idb::save(o, "db", 4.0, "[1]".into(), vec![], vec!["s".into()]).unwrap();

    reopen(&p);
    assert_eq!(idb::list(o), r#"[{"name":"db","version":4}]"#);
    assert_eq!(idb::load(o, "db").unwrap(), r#"{"version":4,"generation":0,"meta":[1],"stores":{"t":[3]}}"#);

    // Nothing readable on disk, and nothing in another profile.
    let raw = std::fs::read(dir.join("profiles/a/sites.db")).unwrap();
    assert!(!raw.windows(6).any(|w| w == b"s3cret") && !raw.windows(12).any(|w| w == b"shop.example"));
    let b = Profile::create("b", "correct horse").unwrap();
    reopen(&b);
    assert_eq!(raccoon_net::script_cookies(&url), "");

    reopen(&p);
    assert_eq!(raccoon_net::script_cookies(&url), "login=s3cret");
    site_data::delete().unwrap();
    reopen(&p);
    assert_eq!(raccoon_net::script_cookies(&url), "");
    assert!(content::stored(o).is_empty());
    site_data::close();
    let _ = std::fs::remove_dir_all(&dir);
}
