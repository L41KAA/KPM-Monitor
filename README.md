# KPM Monitor

A small Rust program that shows your keyboard presses per minute in the terminal.
It counts presses from the last 60 seconds. Releases and held-key repeats do not count.
The program keeps press times in memory. It does not save typed text.

## Run

You need Rust, Cargo, and a 64-bit Linux system. Build the program from the project directory:

```sh
cargo build --release
sudo ./target/release/kpm_monitor
```

The program needs permission to read your keyboard device. The command above uses
`sudo` for that access. Press Ctrl+C to stop.

The program selects the first device in `/dev/input/by-id` whose name contains
both `keyboard` and `kbd`. If it cannot find your keyboard, check its device name.

The rate starts at zero and builds as you type. Each press leaves the count after
60 seconds. Modifier keys, such as Shift, also count.
