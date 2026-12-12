mod duration;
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
