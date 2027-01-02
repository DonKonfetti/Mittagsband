use super::*;
use crate::application::{
    acquire_allocation_lock,
    tests::{error_code, names, setup},
};
use rusqlite::Connection;

const FIRST: &str = "mittagsband.sqlite";
const SECOND: &str = "mittagsband-wiederhergestellt-1.sqlite";
const THIRD: &str = "mittagsband-wiederhergestellt-2.sqlite";

fn context() -> Context {
    Context::background()
}

fn current(app: &Service) -> Current {
    app.inspect(&context()).unwrap()
}

/// Still a database other programs can write to, but one table is missing.
fn damage(app: &Service) -> Connection {
    let db = Connection::open(app.active_path().unwrap()).unwrap();
    db.execute_batch("ALTER TABLE wishes RENAME TO weg")
        .unwrap();
    db
}

fn first_name(path: &Path) -> String {
    let db = Connection::open(path).unwrap();
    db.query_row("SELECT first_name FROM students", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn a_backup_opens_a_new_computer() {
    let (_source, _, backup) = setup();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path().join("neu"), None);
    assert_eq!(current(&app), Current::Missing);
    assert!(!app.directory.exists());
    app.restore_beside(&context(), &Current::Missing, &backup)
        .unwrap();
    assert_eq!(current(&app), Current::Readable(Box::new(backup.clone())));
    assert_eq!(names(&app.directory), [FIRST]);
    // A readable plan is never put aside this way, whatever the caller claims.
    for seen in [Current::Missing, current(&app)] {
        let result = app.restore_beside(&context(), &seen, &Snapshot::default());
        assert_eq!(error_code(result), "conflict");
    }
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
    assert_eq!(names(&app.directory), [FIRST]);
}

#[test]
fn a_backup_may_list_its_records_in_any_order() {
    let file = include_bytes!("../../../../examples/two-periods.json");
    let mut backup = store::decode_backup(&context(), file.as_slice()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for name in ["wie-geliefert", "umgekehrt"] {
        let app = Service::new(dir.path().join(name), None);
        app.restore_beside(&context(), &Current::Missing, &backup)
            .unwrap();
        let stored = app.snapshot(&context()).unwrap();
        assert!(stored.same_records(&backup));
        backup.input.students.reverse();
        backup.input.offers.reverse();
        backup.input.wishes.reverse();
        backup.allocations.reverse();
        backup.period_results.reverse();
        backup.allocation_runs.reverse();
        assert!(stored != backup && stored.same_records(&backup));
    }
    let stored = backup.clone();
    backup.input.students[0].first_name.push('x');
    assert!(!stored.same_records(&backup));
    backup = stored.clone();
    backup.allocations.pop();
    assert!(!stored.same_records(&backup));
}

#[test]
fn an_unreadable_plan_stays_untouched_beside_the_restored_one() {
    let (_dir, app, backup) = setup();
    let wal = with_suffix(&app.db_path, "-wal");
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    fs::write(&wal, "altes WAL").unwrap();
    let seen = current(&app);
    assert_eq!(seen, Current::Unreadable(app.db_path.clone()));
    app.restore_beside(&context(), &seen, &backup).unwrap();
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
    assert_eq!(
        app.active_path().unwrap(),
        app.directory.join(SECOND),
        "{:?}",
        names(&app.directory)
    );

    // The restored plan can be edited, replaced and saved like any other.
    let ctx = context();
    app.restore(&ctx, &backup, &Snapshot::default()).unwrap();
    app.restore(&ctx, &Snapshot::default(), &backup).unwrap();
    app.init(&ctx).unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), backup);

    // It may break as well.
    fs::write(app.directory.join(SECOND), "auch kaputt").unwrap();
    let seen = current(&app);
    app.restore_beside(&ctx, &seen, &backup).unwrap();
    assert_eq!(app.active_path().unwrap(), app.directory.join(THIRD));
    assert_eq!(app.snapshot(&ctx).unwrap(), backup);

    assert_eq!(fs::read(&app.db_path).unwrap(), b"keine Datenbank");
    assert_eq!(fs::read(&wal).unwrap(), b"altes WAL");
    assert_eq!(
        fs::read(app.directory.join(SECOND)).unwrap(),
        b"auch kaputt"
    );
    app.reinitialize(&ctx).unwrap();
    assert_eq!(app.snapshot(&ctx).unwrap(), Snapshot::default());
    assert_eq!(fs::read(&app.db_path).unwrap(), b"keine Datenbank");
}

#[test]
fn changes_by_another_program_are_never_lost() {
    let (_dir, app, backup) = setup();
    let other = damage(&app);
    let seen = current(&app);
    let rename = |name: &str| {
        other
            .execute("UPDATE students SET first_name=?1", [name])
            .unwrap()
    };
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let result = app.restore_beside(&context(), &seen, &backup);
    assert_eq!(error_code(result), "database_in_use");
    rename("Vorher");
    other.execute_batch("COMMIT").unwrap();
    app.restore_beside(&context(), &seen, &backup).unwrap();
    assert_eq!(first_name(&app.db_path), "Vorher");
    // The other program does not know about the backup and carries on.
    rename("Danach");
    assert_eq!(first_name(&app.db_path), "Danach");
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
}

#[test]
fn leftover_journals_never_reach_the_restored_database() {
    let (_source, _, backup) = setup();
    for suffix in SIDECARS {
        let dir = tempfile::tempdir().unwrap();
        let app = Service::new(dir.path(), None);
        let left = with_suffix(&app.db_path, suffix);
        let next = with_suffix(&dir.path().join(SECOND), suffix);
        fs::write(&left, "alt").unwrap();
        fs::write(&next, "auch alt").unwrap();
        app.restore_beside(&context(), &Current::Missing, &backup)
            .unwrap();
        assert_eq!(app.active_path().unwrap(), dir.path().join(THIRD));
        assert_eq!(app.snapshot(&context()).unwrap(), backup);
        assert_eq!(fs::read(&left).unwrap(), b"alt");
        assert_eq!(fs::read(&next).unwrap(), b"auch alt");
    }
}

#[test]
fn a_database_created_in_the_last_moment_is_not_replaced() {
    let (_source, _, backup) = setup();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    // A program without our lock wins the race for the free name.
    let target = app.free_path().unwrap();
    assert_eq!(target, app.db_path);
    fs::write(&target, "fremd").unwrap();
    let staged = dir.path().join("neu");
    let result = publish(&context(), &backup, &staged, &target);
    assert_eq!(error_code(result), "conflict");
    assert_eq!(fs::read(&target).unwrap(), b"fremd");
    let result = app.restore_beside(&context(), &Current::Missing, &backup);
    assert_eq!(error_code(result), "conflict");
    assert_eq!(names(dir.path()), [FIRST]);
}

#[test]
fn a_crash_before_the_backup_is_complete_changes_nothing_and_leaves_no_copy() {
    for missing in [true, false] {
        let (_dir, app, backup) = setup();
        if missing {
            fs::remove_file(&app.db_path).unwrap();
            let _ = fs::remove_file(with_suffix(&app.db_path, "-journal"));
        } else {
            fs::write(&app.db_path, "keine Datenbank").unwrap();
        }
        let seen = current(&app);
        let staging = app.directory.join(".mittagsband.sqlite.neu-Abc123");
        fs::create_dir(&staging).unwrap();
        for suffix in ["", "-journal"] {
            fs::write(with_suffix(&staging.join(STAGED), suffix), "Schülerdaten").unwrap();
        }
        // While the restore is running, others leave its files alone.
        let lock = acquire_creation_lock(&app.db_path).unwrap();
        assert_eq!(current(&app), seen);
        assert!(staging.join(STAGED).exists());
        drop(lock);
        assert_eq!(current(&app), seen);
        assert!(!staging.exists());
        app.restore_beside(&context(), &seen, &backup).unwrap();
        assert_eq!(app.snapshot(&context()).unwrap(), backup);
    }
}

#[test]
fn a_failed_restore_changes_nothing() {
    let (_dir, app, backup) = setup();
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    let seen = current(&app);
    let mut invalid = backup.clone();
    let student = invalid.input.students[0].clone();
    invalid.input.students.push(student);
    assert!(app.restore_beside(&context(), &seen, &invalid).is_err());
    let lock = acquire_allocation_lock(&app.db_path).unwrap();
    let result = app.restore_beside(&context(), &seen, &backup);
    assert_eq!(error_code(result), "conflict");
    drop(lock);
    assert_eq!(fs::read(&app.db_path).unwrap(), b"keine Datenbank");
    assert_eq!(names(&app.directory), [FIRST]);
}

#[test]
fn creating_a_plan_waits_for_a_running_restore() {
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path().join("neu"), None);
    let lock = acquire_creation_lock(&app.db_path).unwrap();
    assert_eq!(error_code(app.init(&context())), "conflict");
    let result = app.restore_beside(&context(), &Current::Missing, &Snapshot::default());
    assert_eq!(error_code(result), "conflict");
    assert!(!app.has_database().unwrap());
    drop(lock);
    app.init(&context()).unwrap();
    // The same lock as for an allocation, although the file appeared only afterwards.
    let _lock = acquire_allocation_lock(&app.db_path).unwrap();
    assert!(acquire_creation_lock(&app.db_path).is_err());
}

#[test]
fn databases_that_are_not_damaged_are_never_put_aside() {
    let (_dir, app, backup) = setup();
    let db = Connection::open(&app.db_path).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert_eq!(error_code(app.inspect(&context())), "database_in_use");
    db.execute_batch("ROLLBACK").unwrap();
    assert_eq!(current(&app), Current::Readable(Box::new(backup.clone())));

    db.execute_batch("PRAGMA ignore_check_constraints=ON; UPDATE schema_migrations SET version=7;")
        .unwrap();
    drop(db);
    assert_eq!(error_code(app.inspect(&context())), "database_newer");
    let result = app.restore_beside(&context(), &Current::Missing, &backup);
    assert_eq!(error_code(result), "database_newer");
    // The CLI keeps its established code for both older and newer versions.
    assert_eq!(error_code(app.snapshot(&context())), "schema_incompatible");
    assert_eq!(names(&app.directory), [FIRST]);
}

#[cfg(unix)]
#[test]
fn an_inaccessible_database_is_not_damaged() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, app, _) = setup();
    fs::set_permissions(&app.db_path, fs::Permissions::from_mode(0o000)).unwrap();
    // Root may read everything.
    if File::open(&app.db_path).is_err() {
        assert_eq!(error_code(app.inspect(&context())), "database_unreadable");
    }
}

#[test]
fn only_exact_names_of_regular_files_count_as_restored_plans() {
    let (dir, app, backup) = setup();
    for name in [
        "mittagsband-wiederhergestellt-.sqlite",
        "mittagsband-wiederhergestellt-0.sqlite",
        "mittagsband-wiederhergestellt-07.sqlite",
        "mittagsband-wiederhergestellt-7 (Kopie).sqlite",
        "mittagsband-wiederhergestellt-7.sqlite-journal",
        "mittagsband-wiederhergestellt-7.db",
        "mittagsband-wiederhergestellt-4294967295.sqlite",
        "andere-wiederhergestellt-7.sqlite",
    ] {
        fs::write(dir.path().join(name), "x").unwrap();
    }
    fs::create_dir(dir.path().join(SECOND)).unwrap();
    assert_eq!(app.active_path().unwrap(), app.db_path);
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    app.restore_beside(&context(), &current(&app), &backup)
        .unwrap();
    assert_eq!(app.active_path().unwrap(), dir.path().join(THIRD));

    // Another database in the same directory is a plan of its own.
    let other = Service::new(dir.path(), Some(dir.path().join("eigene.sqlite")));
    assert_eq!(current(&other), Current::Missing);
    let other = Service::new(dir.path(), Some(dir.path().join("mittagsband.db")));
    fs::write(&other.db_path, "kaputt").unwrap();
    assert_eq!(
        current(&other),
        Current::Unreadable(dir.path().join("mittagsband-wiederhergestellt-7.db"))
    );
    other
        .restore_beside(&context(), &current(&other), &Snapshot::default())
        .unwrap();
    other.reinitialize(&context()).unwrap();
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
}

#[test]
fn the_database_name_may_be_unusual() {
    let (_source, _, backup) = setup();
    let dir = tempfile::tempdir().unwrap();
    let names = [
        std::ffi::OsString::from("Prüfung ohne Endung"),
        std::ffi::OsString::from("plan.sqlite-wiederhergestellt-alt"),
        #[cfg(target_os = "linux")]
        std::os::unix::ffi::OsStringExt::from_vec(b"plan-\xff.sqlite".to_vec()),
    ];
    for name in names {
        let app = Service::new(dir.path(), Some(dir.path().join(&name)));
        fs::write(&app.db_path, "keine Datenbank").unwrap();
        for _ in 0..2 {
            let seen = current(&app);
            app.restore_beside(&context(), &seen, &backup).unwrap();
            assert_eq!(app.snapshot(&context()).unwrap(), backup, "{name:?}");
            fs::write(app.active_path().unwrap(), "kaputt").unwrap();
        }
    }
    // A name that leaves no room for the addition is an error, not an endless search. On Windows
    // SQLite cannot even open it.
    let app = Service::new(dir.path(), Some(dir.path().join("x".repeat(245))));
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    let seen = app.inspect(&context());
    let result = seen.and_then(|seen| app.restore_beside(&context(), &seen, &backup));
    assert!(result.is_err());
    assert_eq!(fs::read(&app.db_path).unwrap(), b"keine Datenbank");
}

#[test]
fn a_restored_plan_is_only_reached_through_the_original_name() {
    let (_dir, app, backup) = setup();
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    app.restore_beside(&context(), &current(&app), &backup)
        .unwrap();
    for name in [SECOND, THIRD, "MITTAGSBAND-V6-Wiederhergestellt-1.sqlite"] {
        let direct = Service::new(&app.directory, Some(app.directory.join(name)));
        let ctx = context();
        assert_eq!(error_code(direct.snapshot(&ctx)), "database_restored");
        assert_eq!(error_code(direct.init(&ctx)), "database_restored");
        assert_eq!(error_code(direct.reinitialize(&ctx)), "database_restored");
        let harmless = app.directory.join("x.json");
        let result = direct.export_backup(&ctx, &harmless);
        assert_eq!(error_code(result), "database_restored");
        let result = direct.restore(&ctx, &backup, &backup);
        assert_eq!(error_code(result), "database_restored");
        assert!(!with_suffix(&direct.db_path, ".allocation.lock").exists());
    }
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
}

#[test]
fn exports_never_replace_databases_of_another_plan() {
    let (_dir, app, backup) = setup();
    let other = Service::new(&app.directory, Some(app.directory.join("andere.sqlite")));
    fs::write(&other.db_path, "keine Datenbank").unwrap();
    other
        .restore_beside(&context(), &current(&other), &backup)
        .unwrap();
    let active = other.active_path().unwrap();
    let hidden = app.directory.join("tarnung.json");
    fs::copy(&active, &hidden).unwrap();
    let lock = with_suffix(&other.db_path, ".allocation.lock");
    for target in [active, hidden, lock, with_suffix(&other.db_path, "-WAL")] {
        let before = fs::read(&target).ok();
        assert!(app.export_backup(&context(), &target).is_err());
        assert!(app.export_new_backup(&context(), &target).is_err());
        assert_eq!(fs::read(&target).ok(), before, "{target:?}");
    }
    assert_eq!(other.snapshot(&context()).unwrap(), backup);
}

#[test]
fn exports_keep_the_name_of_the_first_plan_free() {
    let (_source, _, backup) = setup();
    let dir = tempfile::tempdir().unwrap();
    let other = Service::new(dir.path(), Some(dir.path().join("andere.sqlite")));
    other
        .restore_beside(&context(), &Current::Missing, &backup)
        .unwrap();
    for name in [FIRST, "MITTAGSBAND.sqlite", SECOND] {
        let target = dir.path().join(name);
        assert!(other.export_backup(&context(), &target).is_err(), "{name}");
        assert!(!target.exists());
    }
}

#[test]
fn the_last_number_is_not_exceeded() {
    let (_dir, app, backup) = setup();
    let last = restored(&app.db_path, LAST);
    fs::write(&last, "kaputt").unwrap();
    let seen = current(&app);
    assert_eq!(seen, Current::Unreadable(last));
    assert!(app.restore_beside(&context(), &seen, &backup).is_err());
    assert_eq!(current(&app), seen);
}

#[test]
fn exports_never_replace_a_restored_plan() {
    let (_dir, app, backup) = setup();
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    app.restore_beside(&context(), &current(&app), &backup)
        .unwrap();
    for name in [FIRST, SECOND, THIRD] {
        let target = app.directory.join(name);
        assert!(app.export_backup(&context(), &target).is_err(), "{name}");
    }
    let journal = with_suffix(&app.directory.join(SECOND), "-journal");
    assert!(app.export_backup(&context(), &journal).is_err());
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
}

#[cfg(unix)]
#[test]
fn everyone_finds_the_same_plan_through_a_link() {
    let (_source, other, backup) = setup();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), None);
    std::os::unix::fs::symlink(&other.db_path, &app.db_path).unwrap();
    assert_eq!(current(&app), Current::Readable(Box::new(backup.clone())));
    fs::write(&other.db_path, "keine Datenbank").unwrap();
    app.restore_beside(&context(), &current(&app), &backup)
        .unwrap();
    for service in [&app, &other] {
        assert_eq!(service.snapshot(&context()).unwrap(), backup);
        let active = service.active_path().unwrap();
        assert_eq!(active.file_name().unwrap(), SECOND);
    }
    assert!(app.db_path.is_symlink());

    // The target may be on a drive that is not connected: do not start all over.
    fs::remove_file(&app.db_path).unwrap();
    std::os::unix::fs::symlink(dir.path().join("fehlt"), &app.db_path).unwrap();
    assert_eq!(error_code(app.inspect(&context())), "database_unreadable");
    assert_eq!(error_code(app.init(&context())), "database_unreadable");
    let result = app.restore_beside(&context(), &Current::Missing, &backup);
    assert_eq!(error_code(result), "database_unreadable");
    assert!(app.db_path.is_symlink() && !dir.path().join("fehlt").exists());
}

#[cfg(unix)]
#[test]
fn links_in_reserved_places_never_reach_other_plans() {
    use std::os::unix::fs::symlink;
    let (_source, other, backup) = setup();
    let (_dir, app, _) = setup();
    fs::write(&app.db_path, "keine Datenbank").unwrap();
    symlink(&other.db_path, app.directory.join(SECOND)).unwrap();
    let foreign = tempfile::tempdir().unwrap();
    fs::write(foreign.path().join(STAGED), "fremd").unwrap();
    let staging = app.directory.join(".mittagsband.sqlite.neu-Abc123");
    symlink(foreign.path(), staging).unwrap();
    let seen = current(&app);
    assert_eq!(seen, Current::Unreadable(app.db_path.clone()));
    app.restore_beside(&context(), &seen, &Snapshot::default())
        .unwrap();
    assert_eq!(app.active_path().unwrap(), app.directory.join(THIRD));
    assert_eq!(other.snapshot(&context()).unwrap(), backup);
    assert_eq!(fs::read(foreign.path().join(STAGED)).unwrap(), b"fremd");
}

#[cfg(unix)]
#[test]
fn an_inaccessible_directory_is_explained() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, app, _) = setup();
    let permit = |mode| fs::set_permissions(&app.directory, fs::Permissions::from_mode(mode));
    permit(0o000).unwrap();
    // Root may read everything.
    if fs::read_dir(&app.directory).is_err() {
        assert_eq!(error_code(app.inspect(&context())), "database_unreadable");
    }
    permit(0o700).unwrap();
}

fn finished(directory: &Path) -> NamedTempFile {
    let mut file = NamedTempFile::new_in(directory).unwrap();
    file.write_all(b"Sicherung").unwrap();
    file
}

#[test]
fn the_fallback_for_simple_drives_is_private_and_never_overwrites() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("sicherung.json");
    persist_reserved(finished(directory.path()), &target).unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"Sicherung");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    for existing in ["wichtig", ""] {
        fs::write(&target, existing).unwrap();
        let result = persist_reserved(finished(directory.path()), &target);
        assert_eq!(error_code(result), "backup_exists");
        assert_eq!(fs::read(&target).unwrap(), existing.as_bytes());
    }
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
}

#[test]
fn a_failed_fallback_removes_only_its_own_file() {
    let directory = tempfile::tempdir().unwrap();
    let target = directory.path().join("sicherung.json");
    // The finished file has disappeared, as if the drive had been removed.
    let lost = finished(directory.path());
    fs::remove_file(lost.path()).unwrap();
    assert!(persist_reserved(lost, &target).is_err());
    assert!(!target.exists());
    // Someone else has replaced the reservation meanwhile.
    fs::write(&target, "fremd").unwrap();
    let result = replace_reservation(finished(directory.path()), &target);
    assert_eq!(error_code(result), "backup_exists");
    assert_eq!(fs::read(&target).unwrap(), b"fremd");
}

#[test]
fn a_locked_plan_is_not_blamed_on_the_destination() {
    let (_dir, app, _) = setup();
    let target = app.directory.join("sicherung.json");
    let db = Connection::open(&app.db_path).unwrap();
    db.execute_batch("BEGIN EXCLUSIVE").unwrap();
    for result in [
        app.export_backup(&context(), &target),
        app.export_input(&context(), &target),
    ] {
        assert_eq!(error_code(result), "database_in_use");
    }
    assert!(!target.exists());
}

/// Reading the plan first, writing it and finishing the change each meet another lock.
#[test]
fn a_locked_plan_is_not_replaced() {
    let locks = [
        "BEGIN EXCLUSIVE",
        "BEGIN IMMEDIATE",
        "BEGIN; SELECT count(*) FROM students",
    ];
    // Each one waits for several seconds.
    std::thread::scope(|scope| {
        for lock in locks {
            scope.spawn(move || {
                let (_dir, app, old) = setup();
                let other = Connection::open(&app.db_path).unwrap();
                other.execute_batch(lock).unwrap();
                let result = app.restore(&context(), &old, &Snapshot::default());
                assert_eq!(error_code(result), "database_in_use", "{lock}");
                other.execute_batch("ROLLBACK").unwrap();
                assert_eq!(app.snapshot(&context()).unwrap(), old, "{lock}");
                app.restore(&context(), &old, &Snapshot::default()).unwrap();
            });
        }
    });
}

#[cfg(unix)]
#[test]
fn a_directory_that_cannot_be_synced_is_refused_before_anything_changes() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, app, _) = setup();
    let place = tempfile::tempdir().unwrap();
    let target = place.path().join("sicherung.json");
    fs::write(&target, "vorherige").unwrap();
    let permit = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    permit(place.path(), 0o300);
    // Root may read everything.
    if fs::read_dir(place.path()).is_err() {
        assert!(app.export_backup(&context(), &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"vorherige");
    }
    permit(place.path(), 0o700);
    assert_eq!(fs::read_dir(place.path()).unwrap().count(), 1);
}

#[test]
fn an_obstacle_next_to_the_plan_is_no_damage() {
    let (_dir, app, backup) = setup();
    let obstacle = with_suffix(&app.db_path, "-shm");
    fs::create_dir(&obstacle).unwrap();
    assert_eq!(error_code(app.inspect(&context())), "database_unreadable");
    fs::remove_dir(&obstacle).unwrap();
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
}

#[test]
fn an_export_never_becomes_the_plan() {
    let (_source, _, backup) = setup();
    let dir = tempfile::tempdir().unwrap();
    let app = Service::new(dir.path(), Some(dir.path().join("Planung.json")));
    app.restore_beside(&context(), &Current::Missing, &backup)
        .unwrap();
    for name in [
        "Planung-wiederhergestellt-1.json",
        "planung-Wiederhergestellt-7.JSON",
        // Some drives take differently composed letters for the same name.
        "Pla\u{308}ne-wiederhergestellt-1.json",
    ] {
        let target = dir.path().join(name);
        assert!(app.export_backup(&context(), &target).is_err(), "{name}");
        assert!(!target.exists());
    }
    // Windows takes this for the same extension.
    let padded = Service::new(dir.path(), Some(dir.path().join("Planung.json ")));
    let target = dir.path().join("Planung-wiederhergestellt-1.json");
    assert!(padded.export_target(&target).is_err());
    // Harmless anywhere else.
    let elsewhere = tempfile::tempdir().unwrap();
    let target = elsewhere.path().join("Planung-wiederhergestellt-1.json");
    assert_eq!(app.export_backup(&context(), &target).unwrap(), target);
    assert_eq!(app.snapshot(&context()).unwrap(), backup);
}

#[test]
fn a_backup_nested_too_deeply_is_refused_while_reading() {
    let (dir, _, mut backup) = setup();
    let deep = format!("{}{}", "[".repeat(1_500), "]".repeat(1_500));
    let deep = crate::domain::parse_json_value(&deep).unwrap();
    backup.input.students[0]
        .attributes
        .insert("tief".into(), deep);
    let file = dir.path().join("tief.json");
    let text = crate::domain::canonical_json(&backup).unwrap();
    fs::write(&file, text).unwrap();
    assert_eq!(error_code(read_backup(&context(), &file)), "backup_invalid");
}
