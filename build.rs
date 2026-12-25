fn main() {
    // The translations end up inside the program, but Cargo cannot know that by itself.
    println!("cargo::rerun-if-changed=locales");
}
