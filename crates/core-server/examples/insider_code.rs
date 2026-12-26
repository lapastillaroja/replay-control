//! Offline issuer for the rotating members-only Patreon post. Never run in release CI.
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    rand::SystemRandom,
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{
    env,
    error::Error,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let usage = "Use init <absolute-key-path> or issue <absolute-key-path> <start-unix> <end-unix> <output>";
    let path = Path::new(args.get(1).ok_or(usage)?);
    if !path.is_absolute()
        || path
            .parent()
            .ok_or(usage)?
            .canonicalize()?
            .starts_with(env::current_dir()?.canonicalize()?)
    {
        return Err("Keep the signing key outside the checkout".into());
    }
    let private = |file: &Path| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(file)
    };
    match args.as_slice() {
        [command, _] if command == "init" => {
            let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
                .map_err(|_| "Key generation failed")?;
            let pair = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).map_err(|_| "Invalid key")?;
            private(path)?.write_all(bytes.as_ref())?;
            println!(
                "RC_INSIDER_PUBLIC_KEY={}",
                URL_SAFE_NO_PAD.encode(pair.public_key().as_ref())
            );
        }
        [command, _, start, end, output] if command == "issue" => {
            let start = start.parse::<u64>()?;
            let end = end.parse::<u64>()?;
            if start >= end {
                return Err("End must be later than start".into());
            }
            let meta = fs::symlink_metadata(path)?;
            if !meta.is_file() || meta.mode() & 0o077 != 0 {
                return Err("Expected a private key file with mode 0600".into());
            }
            let pair = Ed25519KeyPair::from_pkcs8(&fs::read(path)?).map_err(|_| "Invalid key")?;
            let payload = format!("rc1.k1.replay-control.{start}.{end}");
            let signature = URL_SAFE_NO_PAD.encode(pair.sign(payload.as_bytes()).as_ref());
            let output = Path::new(output);
            if !output.is_absolute()
                || output
                    .parent()
                    .ok_or(usage)?
                    .canonicalize()?
                    .starts_with(env::current_dir()?.canonicalize()?)
            {
                return Err("Write the member code outside the checkout".into());
            }
            writeln!(private(output)?, "{payload}.{signature}")?;
        }
        _ => return Err(usage.into()),
    }
    Ok(())
}
