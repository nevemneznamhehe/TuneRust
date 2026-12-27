fn main() {
    println!("cargo:rerun-if-env-changed=SPOTIFY_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=DISCORD_CLIENT_ID");
}
