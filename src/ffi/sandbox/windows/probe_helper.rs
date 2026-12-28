// Standalone Windows sandbox probe used by `tests/sandbox_windows.rs`.
//
// This file is NOT compiled as part of the swarmio crate. The integration
// tests compile it with `rustc` into a tiny helper executable (no project
// dependencies) and launch that executable inside the AppContainer. It reports
// the real AppContainer token facts and executes filesystem/process actions
// listed in `swarmio_probe_actions.txt` in its current directory.
//
// It only links system DLLs (kernel32/advapi32 + the Rust std runtime).

use std::env;
use std::fs;
use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

type Handle = *mut core::ffi::c_void;
type Psid = *mut core::ffi::c_void;

const TOKEN_QUERY: u32 = 0x0008;
const TOKEN_IS_APP_CONTAINER: i32 = 29;
const TOKEN_CAPABILITIES: i32 = 30;
const TOKEN_APP_CONTAINER_SID: i32 = 31;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn LocalFree(memory: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: i32,
        info: *mut core::ffi::c_void,
        length: u32,
        returned: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: Psid, out: *mut *mut u16) -> i32;
}

fn sid_to_string(sid: Psid) -> Option<String> {
    if sid.is_null() {
        return None;
    }
    let mut buffer: *mut u16 = std::ptr::null_mut();
    let ok = unsafe { ConvertSidToStringSidW(sid, &mut buffer) };
    if ok == 0 || buffer.is_null() {
        return None;
    }
    let mut length = 0usize;
    loop {
        let unit = unsafe { *buffer.add(length) };
        if unit == 0 {
            break;
        }
        length += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(buffer, length) };
    let text = String::from_utf16_lossy(slice);
    unsafe {
        LocalFree(buffer.cast());
    }
    Some(text)
}

fn token_info(token: Handle, class: i32) -> Option<Vec<u8>> {
    let mut required: u32 = 0;
    unsafe {
        GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut required);
    }
    if required == 0 {
        return None;
    }
    let mut buffer = vec![0u8; required as usize];
    let ok = unsafe {
        GetTokenInformation(
            token,
            class,
            buffer.as_mut_ptr().cast(),
            required,
            &mut required,
        )
    };
    if ok == 0 {
        return None;
    }
    Some(buffer)
}

fn print_token_facts() {
    let mut token: Handle = std::ptr::null_mut();
    let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if ok == 0 {
        println!("token_error=open process token failed");
        return;
    }
    let is_appcontainer = token_info(token, TOKEN_IS_APP_CONTAINER)
        .map(|buffer| {
            if buffer.len() >= 4 {
                let value: u32 =
                    unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<u32>()) };
                value != 0
            } else {
                false
            }
        })
        .unwrap_or(false);
    println!("is_app_container={is_appcontainer}");

    if let Some(buffer) = token_info(token, TOKEN_APP_CONTAINER_SID) {
        if buffer.len() >= std::mem::size_of::<usize>() {
            let sid: Psid = unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<Psid>()) };
            match sid_to_string(sid) {
                Some(text) => println!("app_container_sid={text}"),
                None => println!("app_container_sid=none"),
            }
        }
    }

    if let Some(buffer) = token_info(token, TOKEN_CAPABILITIES) {
        if buffer.len() >= 4 {
            let count = unsafe { std::ptr::read_unaligned(buffer.as_ptr().cast::<u32>()) };
            let entries_offset = std::mem::size_of::<usize>();
            let entry_size = std::mem::size_of::<usize>() * 2;
            for index in 0..count as usize {
                let start = entries_offset + index * entry_size;
                if start + entry_size > buffer.len() {
                    break;
                }
                let sid: Psid = unsafe {
                    std::ptr::read_unaligned(buffer.as_ptr().add(start).cast::<Psid>())
                };
                if let Some(text) = sid_to_string(sid) {
                    println!("capability={text}");
                }
            }
        }
    }
    unsafe {
        CloseHandle(token);
    }
}

fn echo_heartbeat(path: &str) {
    loop {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or(0);
        if let Ok(mut file) = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
        {
            let _ = write!(file, "{millis}");
            let _ = file.flush();
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn run_probe() {
    print_token_facts();
    let actions = fs::read_to_string("swarmio_probe_actions.txt").unwrap_or_default();
    for line in actions.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split('|').collect();
        let verb = parts.first().copied().unwrap_or("");
        let argument = parts.get(1).copied().unwrap_or("");
        match verb {
            "read" => match fs::read(argument) {
                Ok(bytes) => println!("action\tread\t{argument}\tok:{}", bytes.len()),
                Err(error) => println!(
                    "action\tread\t{argument}\terr:{}",
                    error.raw_os_error().unwrap_or(-1)
                ),
            },
            "write" => match fs::write(argument, b"probe-write") {
                Ok(()) => println!("action\twrite\t{argument}\tok"),
                Err(error) => println!(
                    "action\twrite\t{argument}\terr:{}",
                    error.raw_os_error().unwrap_or(-1)
                ),
            },
            "list" => match fs::read_dir(argument) {
                Ok(entries) => {
                    let count = entries.count();
                    println!("action\tlist\t{argument}\tok:{count}");
                }
                Err(error) => println!(
                    "action\tlist\t{argument}\terr:{}",
                    error.raw_os_error().unwrap_or(-1)
                ),
            },
            "alloc" => {
                let megabytes: usize = argument.parse().unwrap_or(0);
                let bytes = megabytes.saturating_mul(1024 * 1024);
                let mut buffer: Vec<u8> = Vec::new();
                match buffer.try_reserve_exact(bytes) {
                    Ok(()) => {
                        // Touch each page so the memory is committed against the
                        // job's memory limit.
                        let mut index = 0usize;
                        while index < bytes {
                            buffer.push(1);
                            index += 4096;
                        }
                        println!("action\talloc\t{argument}\tok");
                    }
                    Err(_) => println!("action\talloc\t{argument}\talloc=denied"),
                }
            }
            "spawn_heartbeat" => {
                match env::current_exe().and_then(|exe| {
                    std::process::Command::new(exe)
                        .args(["--heartbeat", argument, "40"])
                        .spawn()
                }) {
                    Ok(mut child) => {
                        println!("action\tspawn_heartbeat\t{argument}\tok");
                        println!("child_pid={}", child.id());
                        let _ = child.wait();
                    }
                    Err(error) => println!(
                        "action\tspawn_heartbeat\t{argument}\terr:{}",
                        error.raw_os_error().unwrap_or(-1)
                    ),
                }
            }
            "spawn_many" => {
                let count: usize = argument.parse().unwrap_or(0);
                let exe = env::current_exe().unwrap_or_default();
                let mut spawned = 0usize;
                for _ in 0..count {
                    match std::process::Command::new(&exe)
                        .args(["--sleep", "5000"])
                        .spawn()
                    {
                        Ok(_child) => spawned += 1,
                        Err(_) => break,
                    }
                }
                println!("action\tspawn_many\t{count}\tspawned={spawned}");
            }
            "sleep" => {
                let millis: u64 = argument.parse().unwrap_or(0);
                std::thread::sleep(Duration::from_millis(millis));
                println!("action\tsleep\t{argument}\tok");
            }
            "tcp" => match TcpStream::connect(argument) {
                Ok(_) => println!("action\ttcp\t{argument}\tok"),
                Err(error) => println!(
                    "action\ttcp\t{argument}\terr:{}",
                    error.raw_os_error().unwrap_or(-1)
                ),
            },
            other => println!("action\t{other}\t{argument}\tunknown"),
        }
    }
    println!("done=1");
    let _ = std::io::stdout().flush();
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() >= 4 && args[1] == "--heartbeat" {
        echo_heartbeat(&args[2]);
        return;
    }
    if args.len() >= 3 && args[1] == "--sleep" {
        let millis: u64 = args[2].parse().unwrap_or(0);
        std::thread::sleep(Duration::from_millis(millis));
        return;
    }
    run_probe();
}
