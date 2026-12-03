//! Zufallssimulation: zwei Rechner bearbeiten, löschen und gleichen ab,
//! während der Server zufällig nicht erreichbar ist oder Antworten verliert.
//!
//! Geprüft wird nach jedem Lauf:
//! - Alle drei Stände stimmen am Ende überein.
//! - Kein lokal geschriebener Inhalt geht verloren, solange ihn niemand
//!   anderes gesehen und bewusst überschrieben oder gelöscht hat.

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;

use drivereloaded_sync_core::testing::FakeRemote;
use support::Client;

const SEEDS: u64 = 30;
const STEPS: usize = 250;
const PATHS: &[&str] = &[
    "a.txt",
    "b.txt",
    "Ordner/c.txt",
    "Ordner/d.txt",
    "Ordner/Unter/e.txt",
];

struct Rng(u64);

impl Rng {
    fn next(&mut self, below: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % below
    }
}

/// Ein Rechner samt den Inhalten, die er geschrieben, aber noch nicht
/// nachweislich auf den Server gebracht hat.
struct Actor {
    client: Client,
    name: &'static str,
    undelivered: BTreeMap<String, Vec<u8>>,
}

impl Actor {
    fn step(&mut self, rng: &mut Rng, counter: &mut u64, remote: &FakeRemote) {
        let path = PATHS[rng.next(PATHS.len() as u64) as usize];
        match rng.next(10) {
            0..=4 => {
                *counter += 1;
                let content = format!("{} #{counter}", self.name).into_bytes();
                self.client.write(path, &content);
                self.undelivered.insert(path.to_owned(), content);
            }
            5..=6 => {
                if self.client.read(path).is_some() {
                    self.client.remove(path);
                    self.undelivered.remove(path);
                }
            }
            _ => {
                let _ = self.client.sync();
                self.forget_delivered(remote);
            }
        }
    }

    /// Was der Server hat (an welchem Pfad auch immer, etwa als
    /// Konfliktkopie), ist angekommen. Danach darf ein anderer Rechner es
    /// bewusst überschreiben oder löschen.
    fn forget_delivered(&mut self, remote: &FakeRemote) {
        let on_server: Vec<Vec<u8>> = remote.contents().into_values().collect();
        self.undelivered
            .retain(|_, content| !on_server.contains(content));
    }
}

fn run(seed: u64) {
    let remote = Arc::new(FakeRemote::new());
    let mut actors = [
        Actor {
            client: Client::new("Laptop", &remote),
            name: "Laptop",
            undelivered: BTreeMap::new(),
        },
        Actor {
            client: Client::new("PC", &remote),
            name: "PC",
            undelivered: BTreeMap::new(),
        },
    ];
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut counter = 0;
    remote.inject_failures(150, seed + 1);

    for _ in 0..STEPS {
        let actor = rng.next(2) as usize;
        actors[actor].step(&mut rng, &mut counter, &remote);
    }

    let undelivered: Vec<Vec<u8>> = actors
        .iter()
        .flat_map(|a| a.undelivered.values().cloned())
        .collect();
    remote.stop_failures();
    for _ in 0..2 {
        for actor in &mut actors {
            actor.client.sync().unwrap_or_else(|e| {
                panic!("Seed {seed}: Abgleich ohne Netzfehler scheiterte: {e}")
            });
        }
    }

    let server = remote.contents();
    for actor in &actors {
        assert_eq!(
            actor.client.contents(),
            server,
            "Seed {seed}: {} weicht vom Server ab",
            actor.name
        );
    }
    for content in undelivered {
        assert!(
            server.values().any(|c| *c == content),
            "Seed {seed}: Inhalt {:?} ging verloren",
            String::from_utf8_lossy(&content)
        );
    }
}

#[test]
fn random_edits_with_network_failures_converge_without_data_loss() {
    for seed in 0..SEEDS {
        run(seed);
    }
}
