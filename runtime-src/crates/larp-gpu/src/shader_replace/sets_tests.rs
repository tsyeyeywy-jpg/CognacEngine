//! The sets laid over the replacements' folder ([`lay_over`]), on containers made here: which file a program
//! gets, what a refused one leaves in use, and what the identity of the replacements follows.

use std::path::PathBuf;

use super::*;

const A: &str = "00000000000000aa";
const B: &str = "00000000000000bb";
const C: &str = "00000000000000cc";

/// A folder of a test's own under the system's temporary one, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let unique = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("larp-shader-replace-{name}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn put(&self, file: &str, bytes: &[u8]) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    /// What the loader reads of the folder with the sets `over` laid over it.
    fn read(&self, over: &[&str]) -> HashMap<(String, &'static str), File> {
        read(&self.0, over).expect("a readable folder")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A container the loader takes: a compute program whose code is `code`, binding the raw SRVs `srvs` of `space1`.
fn container(code: u32, srvs: &[u32]) -> Vec<u8> {
    let words = |words: &[u32]| words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
    let bitcode = [u32::from_le_bytes(*b"BC\xC0\xDE"), code];
    let mut dxil = words(&[0x0005_0066, 8, u32::from_le_bytes(*b"DXIL"), 0x106, 16, 8]);
    dxil.extend(words(&bitcode));
    let mut psv = words(&[0, srvs.len() as u32]);
    if !srvs.is_empty() {
        psv.extend(words(&[24]));
        psv.extend(srvs.iter().flat_map(|&t| words(&[4, 1, t, t, 11, 0])));
    }
    let mut out = b"DXBC".to_vec();
    out.extend([0; 16]);
    let first = 0x20 + 8;
    let second = first + 8 + dxil.len();
    let size = second + 8 + psv.len();
    out.extend(words(&[1, size as u32, 2, first as u32, second as u32]));
    for (name, part) in [(b"DXIL", &dxil), (b"PSV0", &psv)] {
        out.extend(name);
        out.extend(words(&[part.len() as u32]));
        out.extend(part);
    }
    out
}

/// A translated compute program that reads the raw SRVs `srvs` of `space1`.
fn translated(srvs: &[u8]) -> HostShader {
    HostShader {
        stage: HwStage::Cs,
        dxil: b"translated".to_vec(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: srvs.to_vec(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    }
}

/// The path, below the folder, of the file program `hash` gets, and the code the program then has.
fn taken(folder: &Folder, files: &HashMap<(String, &'static str), File>, hash: &str) -> (Option<String>, Vec<u8>) {
    let mut host = translated(&[3]);
    let path = files.get(&(hash.to_owned(), "compute")).and_then(|top| first_taken(top, hash, "compute", &mut host));
    let below = |p: &Path| p.strip_prefix(&folder.0).unwrap().to_string_lossy().replace('\\', "/");
    (path.map(below), host.dxil)
}

/// The container as the loader gives it, its digest set.
fn signed(mut bytes: Vec<u8>) -> Vec<u8> {
    let digest = larp_shader::emit::container_digest(&bytes);
    bytes[4..20].copy_from_slice(&digest);
    bytes
}

#[test]
fn a_set_is_tried_before_the_folder_and_a_refused_file_leaves_what_is_below_it() {
    let folder = Folder::new("sets");
    for (file, code, srvs) in [
        ("00000000000000aa.compute.dxil", 1, [3]),
        ("00000000000000bb.compute.dxil", 2, [3]),
        ("over/00000000000000aa.compute.dxil", 11, [3]),
        // Binds t5, which the translation does not declare.
        ("over/00000000000000bb.compute.dxil", 12, [5]),
        ("over/00000000000000cc.compute.dxil", 13, [5]),
        ("top/00000000000000bb.compute.dxil", 22, [5]),
    ] {
        folder.put(file, &container(code, &srvs));
    }

    // Without the set nothing of it is seen: its folder is not even a file the loader refuses.
    let files = folder.read(&[]);
    assert_eq!(files.len(), 2);
    assert!(files.values().all(|f| f.under.is_none()));
    assert_eq!(taken(&folder, &files, A), (Some("00000000000000aa.compute.dxil".to_owned()), signed(container(1, &[3]))));
    assert_eq!(taken(&folder, &files, C), (None, b"translated".to_vec()));

    let files = folder.read(&["over"]);
    assert_eq!(files.len(), 3);
    assert_eq!(taken(&folder, &files, A), (Some("over/00000000000000aa.compute.dxil".to_owned()), signed(container(11, &[3]))));
    // Refused at the program's first use: the folder's own file, and the translation where there is none.
    assert_eq!(taken(&folder, &files, B), (Some("00000000000000bb.compute.dxil".to_owned()), signed(container(2, &[3]))));
    assert_eq!(taken(&folder, &files, C), (None, b"translated".to_vec()));

    // Two sets, the last one first, and both refused.
    let files = folder.read(&["over", "top"]);
    assert_eq!(files[&(B.to_owned(), "compute")].sets().count(), 3);
    assert_eq!(taken(&folder, &files, B).0.as_deref(), Some("00000000000000bb.compute.dxil"));
    assert_eq!(taken(&folder, &files, A).0.as_deref(), Some("over/00000000000000aa.compute.dxil"));
}

#[test]
fn a_damaged_file_is_refused_and_one_without_a_digest_is_not() {
    let whole = signed(container(1, &[3]));
    // A byte of the code: everything but the digest still holds.
    let damaged = |mut bytes: Vec<u8>| {
        let code = bytes.windows(4).position(|w| w == *b"BC\xC0\xDE").expect("its bitcode") + 4;
        bytes[code] ^= 0x40;
        bytes
    };
    let marked = |mark: u8| {
        let mut bytes = container(3, &[3]);
        bytes[4..20].fill(mark);
        bytes
    };
    let folder = Folder::new("damaged");
    folder.put("00000000000000aa.compute.dxil", &whole);
    folder.put("00000000000000bb.compute.dxil", &damaged(whole.clone()));
    // Its variants and a set's file, all damaged: the program keeps its own file.
    for sub in ["heap-2097152", "nvidia-od", "over"] {
        folder.put(&format!("{sub}/00000000000000aa.compute.dxil"), &damaged(signed(container(2, &[3]))));
    }
    for over in [&[][..], &["over"]] {
        let files = folder.read(over);
        assert_eq!(taken(&folder, &files, A), (Some("00000000000000aa.compute.dxil".to_owned()), whole.clone()));
        let file = &files[&(A.to_owned(), "compute")];
        assert!(!file.digest_set && file.wide.is_none() && file.od.is_none() && file.under.is_none());
        assert_eq!(taken(&folder, &files, B), (None, b"translated".to_vec()));
    }
    // No digest at all, as a compiler without validation writes it, is set as before.
    for mark in 0..=2 {
        folder.put("00000000000000cc.compute.dxil", &marked(mark));
        let files = folder.read(&[]);
        assert!(files[&(C.to_owned(), "compute")].digest_set, "{mark}");
        assert_eq!(taken(&folder, &files, C).1, signed(container(3, &[3])));
    }
    folder.put("00000000000000cc.compute.dxil", &marked(3));
    assert_eq!(taken(&folder, &folder.read(&[]), C), (None, b"translated".to_vec()));
}

#[test]
fn a_file_of_a_set_that_is_no_container_and_a_set_that_is_not_there_leave_the_folder_s_own() {
    let folder = Folder::new("sets-bad");
    folder.put("00000000000000aa.compute.dxil", &container(1, &[3]));
    folder.put("over/00000000000000aa.compute.dxil", &[0; 64]);
    folder.put("over/notes.txt", b"");
    for over in [&["over"][..], &["gone"], &["gone", "over"]] {
        let files = folder.read(over);
        assert_eq!(files.len(), 1, "{over:?}");
        assert_eq!(taken(&folder, &files, A).0.as_deref(), Some("00000000000000aa.compute.dxil"), "{over:?}");
    }
}

#[test]
fn a_set_s_file_takes_the_declarations_below_it_and_has_its_own_wide_build() {
    let folder = Folder::new("sets-wide");
    folder.put("00000000000000aa.compute.dxil", &container(1, &[3]));
    folder.put("00000000000000aa.compute.views", b"0 1 24\nheap\n");
    folder.put("00000000000000aa.compute.interface", b"strides\n");
    folder.put("heap-2097152/00000000000000aa.compute.dxil", &container(2, &[3]));
    folder.put("over/00000000000000aa.compute.dxil", &container(11, &[3]));
    folder.put("over/heap-2097152/00000000000000aa.compute.dxil", &container(12, &[3]));
    folder.put("over/00000000000000bb.compute.dxil", &container(13, &[3]));
    let files = folder.read(&["over"]);
    let top = &files[&(A.to_owned(), "compute")];
    let wide = top.wide.as_deref().unwrap();
    for file in [top, wide] {
        assert_eq!(file.views, [View { k: 0, slot: 1, dword: 24, positions: false }]);
        assert!(file.heap);
        assert!(file.interface.as_ref().is_some_and(|i| i.strides));
    }
    assert_eq!(wide.bytes, signed(container(12, &[3])));
    assert_eq!(top.under.as_ref().unwrap().wide.as_ref().unwrap().bytes, signed(container(2, &[3])));
    assert!(files[&(B.to_owned(), "compute")].wide.is_none());
}

#[test]
fn the_identity_follows_the_sets_in_use_and_no_other() {
    let folder = Folder::new("sets-identity");
    folder.put("00000000000000aa.compute.dxil", &container(1, &[3]));
    folder.put("over/00000000000000aa.compute.dxil", &container(11, &[3]));
    let without = folder_identity(&folder.0, &[]);
    let with = folder_identity(&folder.0, &["over"]);
    assert_ne!(without, with);
    folder.put("over/heap-2097152/00000000000000aa.compute.dxil", &container(12, &[3]));
    assert_eq!(folder_identity(&folder.0, &[]), without, "a set that is not in use");
    let wide = folder_identity(&folder.0, &["over"]);
    assert_ne!(wide, with, "a set's wide build");
    folder.put("over/00000000000000aa.compute.dxil", &container(21, &[3]));
    assert_ne!(folder_identity(&folder.0, &["over"]), wide, "a set's file");
    assert_ne!(folder_identity(&folder.0, &["gone"]), without, "a set that is in use and not there");
}

#[test]
fn only_a_diagnostics_build_lays_the_counting_set() {
    assert!(laid_over(false).is_empty());
    assert_eq!(laid_over(true), ["rt-counts"]);
}
