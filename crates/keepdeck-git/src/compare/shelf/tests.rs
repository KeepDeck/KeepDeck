use super::super::{list::Body, parse, room::Used, Change};
use super::*;
use std::cell::Cell;
use std::fs;
use std::sync::atomic::AtomicBool;

fn raw(name: &str, files: usize) -> Vec<u8> {
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    let long = "d/".repeat(100 * 1024);
    let row = |n| match n % 2 {
        _ if n == 7 => format!(":000000 120000 {} {b} A\0{long}{name}\0", "0".repeat(40)),
        0 => format!(":100644 100755 {a} {b} M\0{name}/{n}\0"),
        _ => format!(":100644 100644 {a} {b} R090\0{name}\n{n}\0:{name}/{n}\0"),
    };
    (0..files).map(row).collect::<String>().into_bytes()
}

fn listing(name: &str, files: usize) -> Result<Listing, Error> {
    Ok(Listing::new(raw(name, files), 40, &AtomicBool::new(false))?)
}

fn changes(name: &str, files: usize) -> Vec<Change> {
    let changes = parse(&raw(name, files), 40, &AtomicBool::new(false));
    changes.ok().unwrap()
}

fn size(files: usize) -> usize {
    listing("a", files).ok().unwrap().size()
}

fn free(room: &Room) -> bool {
    *room.used() == Used::default()
}

const GO: &dyn Fn() -> bool = &|| false;

fn never() -> Result<Listing, Error> {
    panic!("asked Git again")
}

#[test]
fn two_lists_that_fit_only_one_at_a_time_are_each_made_once() {
    let shared = Arc::<Shared>::default();
    let shelf = Shelf::with(shared.clone(), size(300) * 3 / 2);
    let made = Cell::new(0);
    let whole = [changes("a", 300), changes("b", 300)];
    // In turns, out of order and again.
    for index in [0, 299, 7, 7, 150, 0] {
        for (key, name) in ["a", "b"].into_iter().enumerate() {
            let list = shelf.read([key as u8; 32], GO, || {
                made.set(made.get() + 1);
                listing(name, 300)
            });
            let list = list.unwrap();
            let rest: Result<Vec<_>, _> = list.rows(index, 200).collect();
            let end = 300.min(index + 200);
            assert_eq!(rest.unwrap(), whole[key][index..end]);
            assert_eq!(list.len(), 300);
            assert_eq!(list.get(index).unwrap().as_ref(), whole[key].get(index));
            assert_eq!(list.get(300).unwrap(), None);
        }
    }
    assert_eq!(made.get(), 2);
    let files = [0, 1].map(|key| shelf.read([key; 32], GO, never).unwrap().is_file());
    assert_eq!(files, [false, true]);

    shelf.close();
    assert!(free(&shelf.memory) && free(&shelf.disk) && free(&shared.disk));
}

#[test]
fn one_list_serves_two_openings_and_a_full_shelf_accepts_an_observation_without_a_copy() {
    let rows = [
        (b"dir/\xff\n".as_slice(), 'R', 'M'),
        (b"a".as_slice(), 'M', '.'),
    ];
    let status = |version| StatusListing::measure(version, rows.into_iter(), GO).unwrap();
    let size = status("a").size();
    let shared = Arc::new(Shared::new(std::env::temp_dir(), size));
    let [shelf, other] = [0, 1].map(|_| Shelf::with(shared.clone(), 0));
    let open = |shelf: &Shelf, version| {
        shelf
            .observe_local(GO)
            .unwrap()
            .save(status(version), GO)
            .unwrap()
    };
    let a = open(&shelf, "a").unwrap();
    let b = open(&shelf, "a").unwrap();
    assert!(Arc::ptr_eq(&a, &b) && a.is_file());
    let key = status("a").key();
    for (index, (path, staged, unstaged)) in rows.into_iter().enumerate().cycle().take(6) {
        let list = shelf.local(key).unwrap();
        assert!(Arc::ptr_eq(&list, &a));
        let row = list.local_rows(index, 1).next().unwrap().unwrap();
        assert_eq!(
            (row.path.as_slice(), row.staged, row.unstaged),
            (path, staged, unstaged)
        );
    }
    assert!(open(&other, "a").is_none());
    assert_eq!(shared.disk.free().0, 0);
    assert!(other.local(key).is_none());

    drop((a, b));
    let active = open(&shelf, "another version").unwrap();
    assert!(shelf.local(key).is_none());
    // A continuation can obtain the same observation after eviction. An
    // active file has the entire budget, and there is no second reservation.
    assert!(open(&shelf, "a").is_none());
    assert_eq!(shared.disk.free().0, 0);
    drop(active);
    assert!(open(&shelf, "a").is_some());

    shelf.close();
    other.close();
    assert!(free(&shelf.memory) && free(&shelf.disk) && free(&shared.disk));
}

#[test]
fn git_is_asked_once_for_each_loss_and_never_without_room() {
    // No list of 300 fits in memory. One fits on the disk of all shelves.
    let shared = Arc::new(Shared::new(std::env::temp_dir(), size(300)));
    let [first, second] = [0, 1].map(|_| Shelf::with(shared.clone(), size(100)));
    let made = Cell::new(0);
    let read = |shelf: &Shelf, key: u8, files: usize| {
        shelf.read([key; 32], GO, || {
            made.set(made.get() + 1);
            listing("b", files)
        })
    };
    let reading = read(&first, 0, 300).unwrap();
    let full = Some(Error::Unavailable);
    for _ in 0..3 {
        assert_eq!(read(&second, 1, 300).err(), full);
    }
    assert_eq!(made.take(), 2);
    first.read([0; 32], GO, never).unwrap();

    // Two lists take the place of each other in memory. Each is made again
    // after every loss, and only then.
    for key in [2, 3, 2, 3] {
        for _ in 0..3 {
            read(&second, key, 90).unwrap();
        }
    }
    assert_eq!(made.take(), 4);

    // A reader still uses the file after its shelf has let go of it.
    first.close();
    assert_eq!(read(&second, 1, 300).err(), full);
    second.read([3; 32], GO, never).unwrap();
    assert_eq!(made.take(), 0);
    assert_eq!(reading.get(299).unwrap(), changes("b", 300).pop());
    drop(reading);
    read(&second, 1, 300).unwrap();
    assert_eq!(made.take(), 1);
}

#[test]
fn a_failed_disk_is_named_and_does_not_ask_git_again() {
    let shelf = Shelf::with(Arc::<Shared>::default(), 0);
    let key = [0; 32];
    let list = shelf.read(key, GO, || listing("a", 9)).unwrap();
    let Body::File(file) = &list.body else {
        panic!("kept in memory")
    };
    file.set_len(1).unwrap();
    for _ in 0..2 {
        let list = shelf.read(key, GO, never).unwrap();
        assert_eq!(list.get(1), Err(Error::Unavailable));
    }
    shelf.start_anew(&key);
    let list = shelf.read(key, GO, || listing("a", 9)).unwrap();
    assert_eq!(list.get(1).unwrap().as_ref(), changes("a", 9).get(1));

    // Nothing can be written: memory serves what it has room for.
    let dir = tempfile::tempdir().unwrap();
    let missing = Arc::new(Shared::new(dir.path().join("missing"), ALL_DISK));
    let shelf = Shelf::with(missing.clone(), size(100));
    for key in [1, 2] {
        shelf.read([key; 32], GO, || listing("a", 90)).unwrap();
    }
    let large = shelf.read([3; 32], GO, || listing("a", 300));
    assert_eq!(large.err(), Some(Error::Unavailable));
    assert!(shelf.read([3; 32], GO, never).is_err());
    shelf.start_anew(&[3; 32]);
    fs::create_dir(dir.path().join("missing")).unwrap();
    shelf.read([3; 32], GO, || listing("a", 300)).unwrap();
    shelf.read([2; 32], GO, never).unwrap();
}

#[test]
fn a_closed_shelf_takes_no_list_that_was_being_made() {
    let shared = Arc::<Shared>::default();
    let shelf = Shelf::with(shared.clone(), 0);
    let late = shelf.read([0; 32], GO, || {
        shelf.close();
        listing("a", 9)
    });
    assert_eq!(late.err(), Some(Error::Stale));
    assert_eq!(shelf.read([0; 32], GO, never).err(), Some(Error::Stale));
    assert!(free(&shelf.disk) && free(&shared.disk) && free(&shared.passes));

    // A caller gives up while others make their lists.
    let busy: Vec<_> = (0..PASSES).map(|_| shared.passes.take(0)).collect();
    let calls = Cell::new(0);
    let stop = || {
        calls.set(calls.get() + 1);
        calls.get() > 2
    };
    let other = Shelf::new(shared.clone());
    assert_eq!(other.read([0; 32], &stop, never).err(), Some(Error::Stale));
    drop(busy);
    other.read([0; 32], GO, || listing("a", 9)).unwrap();
}
