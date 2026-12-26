use super::*;
use crate::application::{
    describe, revision,
    tests::{Exact, setup},
};
use std::io::Read;

struct Fixture {
    dir: tempfile::TempDir,
    /// Named by the user.
    other: tempfile::TempDir,
    app: Service,
    now: Snapshot,
    exchange: Exchange,
}

impl Fixture {
    fn new() -> Self {
        let (dir, app, now) = setup();
        let other = tempfile::tempdir().unwrap();
        let exchange = Exchange::new(dir.path(), vec![other.path().into()]);
        Self {
            dir,
            other,
            app,
            now,
            exchange,
        }
    }
    fn allocate(&mut self) {
        self.now = self
            .app
            .allocate_with_backend(&Context::background(), &self.now, "p1", 5, &Exact)
            .unwrap();
    }
    fn export(&self, kind: ExportKind, file: impl Into<String>) -> Result<Exported> {
        let lists = [ExportKind::CourseLists, ExportKind::StudentLists].contains(&kind);
        let query = ExportQuery {
            kind,
            file: file.into(),
            period_id: lists.then(|| "p1".into()),
            home_group: None,
        };
        (self.app).export_file(&Context::background(), &self.exchange, &query)
    }
    fn own(&self) -> PathBuf {
        self.dir.path().join(OWN)
    }
}

fn error<T>(result: Result<T>) -> (String, String) {
    let error = describe(&result.err().expect("Fehler erwartet"));
    (error.code, error.field.unwrap_or_default())
}
fn is(code: &str) -> (String, String) {
    (code.into(), "file".into())
}

#[test]
fn backup_and_planning_data_can_be_read_again() {
    let mut f = Fixture::new();
    f.allocate();
    let ctx = Context::background();
    assert_eq!(error(f.exchange.open("s.json")), is("not_found"));
    let exported = f.export(ExportKind::Backup, "s.json").unwrap();
    assert_eq!(exported.contents, Some(Extent::of(&f.now)));
    assert_eq!(exported.rows, None);
    let backup = store::decode_backup(&ctx, f.exchange.open("s.json").unwrap()).unwrap();
    assert_eq!(backup, f.now);
    // The path from the answer works as well.
    assert!(f.exchange.open(&exported.path).is_ok());

    let target = f.other.path().join("daten.JSON");
    let target = target.to_str().unwrap();
    let exported = f.export(ExportKind::PlanningData, target).unwrap();
    assert_eq!(exported.bytes as u64, fs::metadata(target).unwrap().len());
    let mut text = String::new();
    f.exchange
        .open(target)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert!(!text.contains("allocations"));
    let base = revision(&f.now).unwrap();
    let plan = f.app.plan_import(&ctx, &base, text.as_bytes(), true);
    assert!(plan.unwrap().is_unchanged());

    // Never replaced, whatever it is.
    for name in ["s.json", target] {
        let before = fs::read(f.own().join(name)).unwrap();
        for kind in [ExportKind::Backup, ExportKind::PlanningData] {
            assert_eq!(error(f.export(kind, name)), is("file_exists"));
        }
        assert_eq!(fs::read(f.own().join(name)).unwrap(), before);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (path, mode) in [(f.own(), 0o700), (f.own().join("s.json"), 0o600)] {
            let found = fs::metadata(path).unwrap().permissions().mode();
            assert_eq!(found & 0o777, mode);
        }
    }
}

#[test]
fn files_stay_within_the_directories() {
    let f = Fixture::new();
    f.export(ExportKind::Backup, "da.json").unwrap();
    fs::create_dir(f.own().join("unter")).unwrap();
    f.export(ExportKind::Backup, "unter/da.json").unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("fremd.json"), "{}").unwrap();
    let absolute = |dir: &Path, name: &str| dir.join(name).to_str().unwrap().to_owned();
    for name in [
        "".into(),
        ".".into(),
        "..".into(),
        "../config.json".into(),
        "unter/../../config.json".into(),
        "./../x.json".into(),
        "x.json:strom.json".into(),
        absolute(outside.path(), "fremd.json"),
        absolute(f.dir.path(), "config.json"),
        absolute(f.dir.path(), "mittagsband.sqlite"),
        absolute(f.other.path(), "../fremd.json"),
        f.other.path().to_str().unwrap().into(),
    ] {
        assert_eq!(
            error(f.exchange.open(&name)),
            is("path_not_allowed"),
            "{name}"
        );
        let export = f.export(ExportKind::Backup, name.clone());
        assert_eq!(error(export), is("path_not_allowed"), "{name}");
    }
    for (name, code) in [
        ("fehlt/x.json", "not_found"),
        ("da.json/x.json", "not_found"),
        ("x", "invalid"),
        ("x.csv", "invalid"),
        (".x.json", "invalid"),
    ] {
        assert_eq!(
            error(f.export(ExportKind::Backup, name)),
            is(code),
            "{name}"
        );
    }
    assert_eq!(
        error(f.export(ExportKind::StudentLists, "x.json")).0,
        "not_found"
    );
    // A directory is no file.
    assert_eq!(error(f.exchange.open("unter")), is("not_found"));
    // Nothing unfinished remains.
    let mut names: Vec<_> = fs::read_dir(f.own())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["da.json", "unter"]);
}

#[cfg(unix)]
#[test]
fn links_are_refused_everywhere() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    let foreign = outside.path().join("fremd.json");
    fs::write(&foreign, "{}").unwrap();
    // Instead of the own directory.
    symlink(outside.path(), f.own()).unwrap();
    assert_eq!(error(f.exchange.open("fremd.json")), is("path_not_allowed"));
    assert!(f.export(ExportKind::Backup, "x.json").is_err());
    fs::remove_file(f.own()).unwrap();

    f.export(ExportKind::Backup, "da.json").unwrap();
    symlink(&foreign, f.own().join("link.json")).unwrap();
    symlink(outside.path(), f.own().join("ordner")).unwrap();
    symlink(outside.path().join("neu.json"), f.own().join("tot.json")).unwrap();
    for name in ["link.json", "ordner/fremd.json", "tot.json"] {
        assert_eq!(
            error(f.exchange.open(name)),
            is("path_not_allowed"),
            "{name}"
        );
        let export = f.export(ExportKind::Backup, name);
        assert_eq!(error(export), is("path_not_allowed"), "{name}");
    }
    assert_eq!(fs::read(&foreign).unwrap(), b"{}");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 1);
}

#[test]
fn lists_open_in_a_spreadsheet() {
    let mut f = Fixture::new();
    assert_eq!(
        error(f.export(ExportKind::CourseLists, "x.csv")).0,
        "not_found"
    );
    f.now.input.students[0].last_name = "=Formel".into();
    let ctx = Context::background();
    let stored = f.app.snapshot(&ctx).unwrap();
    let review = f
        .app
        .prepare_change(&ctx, &stored, f.now.input.clone())
        .unwrap();
    f.now = f.app.commit(&ctx, &review).unwrap();
    f.allocate();
    let read = |name: &str| fs::read_to_string(f.own().join(name)).unwrap();
    let courses = f.export(ExportKind::CourseLists, "kurse.csv").unwrap();
    assert_eq!((courses.rows, courses.warning), (Some(1), None));
    assert_eq!(
        read("kurse.csv"),
        "\u{feff}Wochentag;Kurs;Variante;Leitung;Nachname;Vorname;Klasse;Stammgruppe;Erfüllter Wunsch\r\n\
         Dienstag;Basketball;;Beispielleitung;'=Formel;Mira;3;Koalas;1\r\n"
    );
    f.export(ExportKind::StudentLists, "schüler.csv").unwrap();
    assert_eq!(
        read("schüler.csv"),
        "\u{feff}Nachname;Vorname;Klasse;Stammgruppe;Dienstag;Erfüllte Wünsche\r\n\
         '=Formel;Mira;3;Koalas;Basketball;1\r\n"
    );
    let query = |home_group: &str, period: Option<&str>, kind| ExportQuery {
        kind,
        file: format!("{home_group}.csv"),
        period_id: period.map(Into::into),
        home_group: Some(home_group.into()),
    };
    let export = |query: &ExportQuery| f.app.export_file(&ctx, &f.exchange, query);
    let lists = ExportKind::StudentLists;
    assert_eq!(
        export(&query("koalas", Some("p1"), lists)).unwrap().rows,
        Some(1)
    );
    for (query, field) in [
        (query("Pinguine", Some("p1"), lists), "home_group"),
        (query("Koalas", None, lists), "period_id"),
        (query("Koalas", Some("p1"), ExportKind::Backup), "period_id"),
        (query("Koalas", None, ExportKind::Backup), "home_group"),
    ] {
        assert_eq!(error(export(&query)).1, field);
    }
}

#[test]
fn lists_tell_offers_apart_that_look_the_same() {
    offers_have_ids("", "", ";Basketball [Kennung o1];");
    offers_have_ids("01", "1", ";Basketball (01);");
}

#[test]
fn lists_tell_offers_apart_that_a_spreadsheet_shows_as_the_same_date() {
    let mut f = Fixture::new();
    let mut input = f.now.input.clone();
    let mut course = input.courses[0].clone();
    course.id = "c2".into();
    (input.courses[0].name, course.name) = ("01.02.".into(), "1.2.".into());
    input.courses.push(course);
    let mut offer = input.offers[0].clone();
    (offer.id, offer.course_id) = ("o2".into(), "c2".into());
    input.offers.push(offer);
    let ctx = Context::background();
    let review = f.app.prepare_change(&ctx, &f.now, input).unwrap();
    f.now = f.app.commit(&ctx, &review).unwrap();
    f.allocate();
    f.export(ExportKind::CourseLists, "k.csv").unwrap();
    f.export(ExportKind::StudentLists, "s.csv").unwrap();
    let read = |name: &str| fs::read_to_string(f.own().join(name)).unwrap();
    let courses = read("k.csv");
    assert!(courses.contains(";ID o1") && courses.contains(";ID o2"));
    assert!(read("s.csv").contains(";01.02. [Kennung o1];"));
}

fn offers_have_ids(variant: &str, twin_variant: &str, place: &str) {
    let mut f = Fixture::new();
    let mut input = f.now.input.clone();
    let mut twin = input.offers[0].clone();
    twin.id = "zwilling".into();
    // Course lists show the variant in its own cell, where a spreadsheet makes both 1.
    twin.variant = twin_variant.into();
    input.offers[0].variant = variant.into();
    input.offers.push(twin);
    let ctx = Context::background();
    let review = f.app.prepare_change(&ctx, &f.now, input).unwrap();
    f.now = f.app.commit(&ctx, &review).unwrap();
    f.allocate();
    f.export(ExportKind::CourseLists, "k.csv").unwrap();
    f.export(ExportKind::StudentLists, "s.csv").unwrap();
    let read = |name: &str| fs::read_to_string(f.own().join(name)).unwrap();
    let courses = read("k.csv");
    let lines: Vec<_> = courses.lines().collect();
    assert!(lines[0].ends_with(";Angebotskennung"));
    assert!(lines[1].ends_with(";ID o1") && lines[2].ends_with(";ID zwilling"));
    assert!(read("s.csv").contains(place), "{}", read("s.csv"));
}

#[test]
fn lists_tell_students_apart_that_look_the_same() {
    let mut f = Fixture::new();
    let mut input = f.now.input.clone();
    let mut twin = input.students[0].clone();
    twin.id = "zwilling".into();
    input.students.push(twin);
    let mut year = input.student_years[0].clone();
    year.student_id = "zwilling".into();
    // A spreadsheet shows both as 1.
    input.student_years[0].home_group = "01".into();
    year.home_group = "1".into();
    input.student_years.push(year);
    let mut participation = input.participations[0].clone();
    participation.student_id = "zwilling".into();
    input.participations.push(participation);
    let ctx = Context::background();
    let review = f.app.prepare_change(&ctx, &f.now, input).unwrap();
    f.now = f.app.commit(&ctx, &review).unwrap();
    f.allocate();
    for (kind, name) in [
        (ExportKind::CourseLists, "k.csv"),
        (ExportKind::StudentLists, "s.csv"),
    ] {
        f.export(kind, name).unwrap();
        let text = fs::read_to_string(f.own().join(name)).unwrap();
        assert!(text.lines().next().unwrap().ends_with(";Schülerkennung"));
        let ends = |end: &str| text.lines().filter(|line| line.ends_with(end)).count();
        assert_eq!((ends(";ID s1"), ends(";ID zwilling")), (1, 1), "{text}");
    }
}

#[test]
fn a_stale_list_says_so_in_every_row() {
    let mut f = Fixture::new();
    f.allocate();
    let ctx = Context::background();
    let mut input = f.now.input.clone();
    input.restrictions.clear();
    let review = f.app.prepare_change(&ctx, &f.now, input).unwrap();
    f.app.commit(&ctx, &review).unwrap();
    for (kind, name) in [
        (ExportKind::CourseLists, "k.csv"),
        (ExportKind::StudentLists, "s.csv"),
    ] {
        assert!(f.export(kind, name).unwrap().warning.is_some());
        let text = fs::read_to_string(f.own().join(name)).unwrap();
        let mut lines = text.lines();
        assert!(lines.next().unwrap().ends_with(";Hinweis"));
        assert!(lines.all(|line| line.ends_with(";veraltet")));
    }
}

#[test]
fn paths_are_shown_as_users_know_them() {
    for (path, shown) in [
        (r"\\?\C:\Schule\x.json", r"C:\Schule\x.json"),
        (r"\\?\UNC\server\x.json", r"\\?\UNC\server\x.json"),
        ("/home/x.json", "/home/x.json"),
    ] {
        assert_eq!(plain(Path::new(path)), Path::new(shown));
    }
}

/// Whoever loses data by mistake gets it back without moving files around.
#[test]
fn own_backups_can_only_be_read_as_backups() {
    let f = Fixture::new();
    let copy = (f.app).keep_copy(&Context::background(), &f.now, "vorher");
    let copy = copy.unwrap().to_str().unwrap().to_owned();
    assert!(f.exchange.open_backup(&copy).is_ok());
    assert_eq!(error(f.exchange.open(&copy)), is("path_not_allowed"));
    let export = f.export(ExportKind::Backup, copy.replace("vorher", "neu"));
    assert_eq!(error(export), is("path_not_allowed"));
    f.export(ExportKind::Backup, "da.json").unwrap();
    assert!(f.exchange.open_backup("da.json").is_ok());
}
