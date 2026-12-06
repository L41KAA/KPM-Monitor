use std::array::TryFromSliceError;
use std::collections::VecDeque;
use std::io::{Error, ErrorKind, Result, self, Write};
use std::fs::{File, read_dir};
use std::os::fd::{AsFd};
use std::path::{PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::unistd::read;


#[repr(C)]
#[derive(Debug, Clone, Copy)]
struct InputEvent {
    seconds:        i64,
    microseconds:   i64,
    event_type:     u16,
    code:           u16,
    value:          i32,
}


impl InputEvent {
    fn from_bytes(bytes: &[u8]) -> std::result::Result<Self, TryFromSliceError>{
        let bytes: &[u8; 24] = bytes.try_into()?;
        let seconds = i64::from_ne_bytes(bytes[0..8].try_into()?);
        let microseconds = i64::from_ne_bytes(bytes[8..16].try_into()?);
        let event_type = u16::from_ne_bytes(bytes[16..18].try_into()?);
        let code = u16::from_ne_bytes(bytes[18..20].try_into()?);
        let value = i32::from_ne_bytes(bytes[20..24].try_into()?);
        let event = Self {
            seconds,
            microseconds,
            event_type,
            code,
            value,
        };

        Ok(event)
    }
}

#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventType {
    EV_SYN  = 0,
    EV_KEY  = 1,
    EV_MSC  = 4,
}

#[repr(i32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyValue {
    Released    = 0,
    Pressed     = 1,
    Repeated    = 2,
}

/*
 * Function used to find the keyboard event entry in /dev/input/by-id
 */
fn get_keyboard() -> Result<PathBuf> {
    // Get Itterator
    let dir = match read_dir("/dev/input/by-id") {
        Ok(res) => res, 
        Err(e) => {return Err(e)},
    };


    // Walk Files
    for entry in dir {
        match entry {
            Ok(entry) => {
                // Lowercase name
                let filename = entry.file_name();
                let fname = match filename.to_str() {
                    Some(fname) => {fname},
                    None => {continue},
                };

                let lowercase = fname.to_ascii_lowercase();
                
                // Filter out ones we don't want
                if !lowercase.contains("keyboard"){
                   continue 
                }
                if !lowercase.contains("kbd"){
                    continue
                }

                // Found it!
                return Ok(entry.path())
            },

            // Error
            Err(e) => {return Err(e)},
        }
    } 

    // Nothing Found
    Err(Error::new(ErrorKind::NotFound, "No keyboard device found"))
}

/*
 * Function used to obtain a File Descriptor to the keyboard event entry */ 
fn get_kbd_file(path: PathBuf) -> Result<File> {
    // Open File
    let f = match File::open(path.as_path()){
        Ok(f) => f,
        Err(e) => {return Err(e)},
    };

    // Get RawFd (alias of c_int)
    Ok(f)
}

/*
 * Poll the keyboard event fd
 */
fn poll_kbd(kbd: File, deq: &mut VecDeque<Instant>, kpm_rate: Arc<AtomicUsize>) -> Result<()> {
    let kbd_fd = kbd.as_fd();
    let pfd = PollFd::new(kbd_fd, PollFlags::POLLIN);
    let mut fds = [pfd];
    let mut buf = [0u8; 512];
    let mut last_calculation = Instant::now();
    let refresh_rate = Duration::from_millis(250u64);
    loop {
        let res = match poll(&mut fds, PollTimeout::from(250u8)) {
            Ok(res) => res,
            Err(e) => {return Err(e.into())},
        };
        match res {
            0 => {},
            _ => {
                let nb = match read(kbd_fd, &mut buf[..]) {
                    Ok(nb) => nb,
                    Err(e) => {return Err(e.into())},
                };
                let mut iter = buf[..nb].chunks_exact(24);
                while let Some(event) = iter.next(){
                    if !parse_event(event) {
                       continue
                    }

                    let now = Instant::now();
                    deq.push_back(now);
                }
            },
        }
        if last_calculation.elapsed() < refresh_rate {
            continue
        }
        calculate_rate(deq, &kpm_rate);
        last_calculation = Instant::now();
    }
    //Ok(())
}

/*
 * Function used to parse a event from the keyboard
 */
fn parse_event(event: &[u8]) -> bool {
    // Put into Struct
    let event = match InputEvent::from_bytes(&event) {
        Ok(event) => event,
        Err(_) => {
            return false 
        }
    };
    // Filter only Pressed Events
    if event.value != KeyValue::Pressed as i32 {
        return false 
    }
    if event.event_type != EventType::EV_KEY as u16 {
        return false
    }

    return true
}

/*
 * Function to calculate the current keys per minute rate
 */
fn calculate_rate(deq: &mut VecDeque<Instant>, kpm_rate: &Arc<AtomicUsize>) {
    // Get Current time
    let rn = Duration::from_secs(60);

    let too_old = |x: &mut Instant| x.elapsed() >= rn;
    // Remove any older than 60 seconds
    while let Some(_) = deq.pop_front_if(too_old) {
        continue;
    }
    kpm_rate.store(deq.len(), Ordering::Relaxed);
}

/*
 * Function for displaying kpm rate
 */
fn render_graphic(rate: Arc<AtomicUsize>) {
    let interval = Duration::from_secs_f64(1.0 / 60.0);
    let mut next_tick = Instant::now();

    // Actual Loop
    loop {
        let current = rate.load(Ordering::Relaxed);
        print!("\r\x1b[2KCurrent Rate: {current}");
        let _ = match io::stdout().flush() {
            Ok(_) => {},
            Err(_) => {},
        };

        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        } else {
            next_tick = now + interval;
        }
    }
}
fn main() {
    // Find entry
    let kbd = match get_keyboard(){
        Ok(kbd) => {
            //println!("Found Keyboard device: {:?}", kbd);
            kbd
        },
        Err(e) => {
            println!("get_keyboard() failed: {:?}", e);
            return ()
        }
    };

    // Get File Descriptor
    let kbd_file = match get_kbd_file(kbd) {
        Ok(fd) => {
            fd
        },
        Err(e) => {
            println!("get_kbd_fd() failed: {:?}", e);
            return ()
        }
    };

    // Create Ring-Buffer
    let mut deq: VecDeque<Instant> = VecDeque::with_capacity(4096);

    // Create Current Rate value
    let mut kpm_rate = Arc::new(AtomicUsize::new(0));
    let graphic_rate = Arc::clone(&kpm_rate);
    let rate_for_poll = Arc::clone(&kpm_rate);

    let graphic_thread = thread::spawn(move || render_graphic(graphic_rate));

    // Begin Poling
    let _ = poll_kbd(kbd_file, &mut deq, rate_for_poll);


}
