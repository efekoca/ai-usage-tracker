#![cfg(target_os = "macos")]

use ai_usage_tracker_lib::macos_alloc::{MacosAlloc, MMAP_THRESHOLD};

#[global_allocator]
static ALLOC: MacosAlloc = MacosAlloc;

#[test]
fn global_allocator_handles_vec_growth_shrink_and_threads() {
    // Grow across MMAP_THRESHOLD, shrink inside mmap range, then shrink back to system heap.
    let mut v: Vec<u8> = Vec::with_capacity(128);
    let target = MMAP_THRESHOLD * 3 + 12_345;
    for i in 0..target {
        v.push((i % 251) as u8);
    }
    assert_eq!(v.len(), target);
    for (i, &b) in v.iter().enumerate().step_by(4093) {
        assert_eq!(b, (i % 251) as u8);
    }

    // Shrink while staying above MMAP_THRESHOLD (exercises in-place tail munmap).
    let mid = MMAP_THRESHOLD + 65_536;
    v.truncate(mid);
    v.shrink_to_fit();
    assert_eq!(v.len(), mid);
    for (i, &b) in v.iter().enumerate().step_by(4093) {
        assert_eq!(b, (i % 251) as u8);
    }

    // Shrink below MMAP_THRESHOLD (mmap -> System transition).
    v.truncate(4096);
    v.shrink_to_fit();
    assert_eq!(v.len(), 4096);
    for (i, &b) in v.iter().enumerate() {
        assert_eq!(b, (i % 251) as u8);
    }
    drop(v);

    // Zero-initialized large buffer (alloc_zeroed path).
    let zeroed = vec![0u8; MMAP_THRESHOLD * 2];
    assert!(zeroed.iter().all(|&b| b == 0));
    drop(zeroed);

    // Multi-threaded concurrent allocations crossing the threshold.
    let threads: Vec<_> = (0..4)
        .map(|tid| {
            std::thread::spawn(move || {
                for round in 0..6 {
                    let mut buf = Vec::with_capacity(256);
                    let len = MMAP_THRESHOLD + (round + 1) * 131_072 + tid * 4096;
                    buf.resize(len, (tid as u8).wrapping_add(round as u8));
                    assert_eq!(buf[0], (tid as u8).wrapping_add(round as u8));
                    assert_eq!(buf[len - 1], (tid as u8).wrapping_add(round as u8));
                    buf.truncate(1024);
                    buf.shrink_to_fit();
                    assert_eq!(buf.len(), 1024);
                }
            })
        })
        .collect();
    for handle in threads {
        handle.join().unwrap();
    }
}
