#![allow(dead_code)] // Removed once the backends use everything.
mod duration;
mod evdev;
mod repeat;
mod stop;
mod xinput;
mod settings;

fn main() {
    match settings::load() {
        Ok(settings) => println!("{settings:?}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
