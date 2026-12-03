//! `dj-licence-sign`: writes licence files (RL-08, ADR 0040). The owner's tool, run where the
//! private key is kept; never part of the app, never bundled.
//!
//! A private key file holds the key's 32-byte seed as 64 hex characters (for example from
//! `openssl rand -hex 32`, made offline and kept out of every repository). `public-key` prints
//! the matching public key, to be put in `dj_licence::PUBLIC_KEYS`.

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use dj_licence::{Day, Licence, hex, unhex};
use ed25519_dalek::{Signer, SigningKey};

/// Writes licence files.
#[derive(Debug, Parser)]
#[command(name = "dj-licence-sign", version)]
struct Args {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Prints the public key (hex) of a private key file, for the app's embedded keys.
    PublicKey {
        /// The private key file (64 hex characters).
        #[arg(long)]
        key: PathBuf,
    },
    /// Signs a licence and prints the file (or writes it to `--out`).
    Sign {
        /// The private key file (64 hex characters).
        #[arg(long)]
        key: PathBuf,
        /// The product the licence is for.
        #[arg(long, default_value = dj_core::PRODUCT_NAME)]
        product: String,
        /// Who it is for.
        #[arg(long)]
        licensee: String,
        /// The major version it covers.
        #[arg(long)]
        major: u32,
        /// The issue date (YYYY-MM-DD).
        #[arg(long)]
        issued: String,
        /// The last valid day (YYYY-MM-DD), if it expires.
        #[arg(long)]
        expires: Option<String>,
        /// Its id, for revocation (an order number, say).
        #[arg(long)]
        id: String,
        /// Write the file here instead of printing it.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn read_key(path: &PathBuf) -> anyhow::Result<SigningKey> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let seed = unhex::<32>(&text).context("the key file must hold 64 hex characters")?;
    Ok(SigningKey::from_bytes(&seed))
}

#[allow(clippy::print_stdout)] // the command's output
fn main() -> anyhow::Result<()> {
    match Args::parse().command {
        Cmd::PublicKey { key } => {
            println!("{}", hex(read_key(&key)?.verifying_key().as_bytes()));
        }
        Cmd::Sign {
            key,
            product,
            licensee,
            major,
            issued,
            expires,
            id,
            out,
        } => {
            let date =
                |s: &str| Day::parse(s).with_context(|| format!("{s}: not a YYYY-MM-DD date"));
            let licence = Licence {
                product,
                licensee,
                major,
                issued: date(&issued)?,
                expires: expires.as_deref().map(date).transpose()?,
                id,
            };
            licence.validate()?;
            let signature = read_key(&key)?.sign(&licence.signed_bytes()).to_bytes();
            let file = licence.to_file(&signature);
            match out {
                Some(p) => {
                    std::fs::write(&p, file).with_context(|| format!("writing {}", p.display()))?
                }
                None => print!("{file}"),
            }
        }
    }
    Ok(())
}
