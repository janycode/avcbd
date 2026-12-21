//! 诊断工具：直接调用 Application Update 的检查逻辑，观察真实报错。
//! 用法：cargo run --example check_update [代理地址]

use anyvideo::update;

fn main() {
    let proxy = std::env::args().nth(1).unwrap_or_default();
    match update::fetch_latest_release(&proxy) {
        Ok(r) => println!(
            "OK: version={} tag={} exe_url={} size={:?}",
            r.version, r.tag, r.exe_url, r.exe_size
        ),
        Err(e) => {
            eprintln!("ERR: {e}");
            std::process::exit(1);
        }
    }
}