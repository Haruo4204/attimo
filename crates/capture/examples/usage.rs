//! `usage <pid> <seconds>`: what a program and its helpers cost over a while.
#[cfg(windows)]
fn main() {
    use replayed_capture::windows_list::usage_of_tree;
    let args: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let read = || usage_of_tree(args[0] as u32).expect("no such process");
    let (first, start, mut peak) = (read(), std::time::Instant::now(), 0);
    let mut last = first.clone();
    while start.elapsed().as_secs() < args[1] {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        last = read();
        peak = peak.max(last.memory);
    }
    let cpu = (last.cpu_100ns.saturating_sub(first.cpu_100ns)) as f64 / 1e7 / start.elapsed().as_secs_f64();
    println!("{} processes, {:.2}% of one core, {:.1} MB (peak {:.1})", last.pids.len(), cpu * 100.0, last.memory as f64 / 1048576.0, peak as f64 / 1048576.0);
}
#[cfg(not(windows))]
fn main() {}
