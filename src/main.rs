//! mutexes — stress and probe CLI for SigmaMutex/MutexRegistry.
use std::env;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!("  mutexes stress <threads> <iters>   counter correctness under contention");
    eprintln!("  mutexes timeout <ms>               acquire a held lock with deadline");
    eprintln!("  mutexes try                       non-blocking try_lock demo");
    std::process::exit(2);
}

fn stress(threads: usize, iters: usize) -> ExitCode {
    let m = Arc::new(mutexes::SigmaMutex::new(0u64));
    let start = Instant::now();
    let mut hs = Vec::new();
    for _ in 0..threads {
        let m = Arc::clone(&m);
        hs.push(std::thread::spawn(move || {
            for _ in 0..iters {
                *m.lock() += 1;
            }
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let got = *m.lock();
    let want = (threads * iters) as u64;
    let elapsed = start.elapsed();
    println!("threads={threads} iters={iters} counter={got} expected={want} elapsed={elapsed:?}");
    if got == want {
        ExitCode::SUCCESS
    } else {
        eprintln!("mutexes: counter mismatch");
        ExitCode::FAILURE
    }
}

fn timeout(ms: u64) -> ExitCode {
    let m = mutexes::SigmaMutex::new(());
    let _held = m.lock();
    let start = Instant::now();
    let got = m.lock_timeout(Duration::from_millis(ms)).is_some();
    if got {
        println!("acquired after {:?}", start.elapsed());
    } else {
        println!(
            "timed out after {:?} (expected: lock held)",
            start.elapsed()
        );
    }
    ExitCode::SUCCESS
}

fn try_lock() -> ExitCode {
    let m = mutexes::SigmaMutex::new(42);
    {
        let g = m.lock();
        println!("held value={} try_lock={}", *g, m.try_lock().is_some());
    }
    println!("after release try_lock={}", m.try_lock().is_some());
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("stress") if args.len() == 3 => {
            let t: usize = args[1].parse().unwrap_or_else(|_| usage());
            let i: usize = args[2].parse().unwrap_or_else(|_| usage());
            stress(t, i)
        }
        Some("timeout") if args.len() == 2 => {
            let ms: u64 = args[1].parse().unwrap_or_else(|_| usage());
            timeout(ms)
        }
        Some("try") => try_lock(),
        _ => usage(),
    }
}
