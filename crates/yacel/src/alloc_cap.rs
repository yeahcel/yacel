// Aborts the process when a runaway loop allocates more than 1 GiB, so a broken
// variant cannot exhaust the machine's memory before the timeout fires.
extern crate std;
struct Cap;
static USED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn add(n: usize) {
    if USED.fetch_add(n, std::sync::atomic::Ordering::Relaxed) + n > 1 << 30 { std::process::abort() }
}
unsafe impl std::alloc::GlobalAlloc for Cap {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 { add(l.size()); std::alloc::System.alloc(l) }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        USED.fetch_sub(l.size(), std::sync::atomic::Ordering::Relaxed);
        std::alloc::System.dealloc(p, l)
    }
}
#[global_allocator]
static CAP: Cap = Cap;
