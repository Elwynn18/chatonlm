//! Essais des outils du sous-processus (port, environnement, arrêt borné).
//! Les essais de bout en bout (lancement, relance, PDEATHSIG, Job Object)
//! sont ceux du moteur (`engine/tests.rs`) et du moteur d'images
//! (`image_gen/tests.rs`), qui s'en servent.

use std::net::{Ipv4Addr, TcpListener};
#[cfg(unix)]
use std::os::unix::process::{CommandExt, ExitStatusExt};
#[cfg(unix)]
use std::process::Command;
#[cfg(unix)]
use std::time::{Duration, Instant};

use super::*;

#[test]
fn ports_avoid_ollama_and_the_test_instance() {
    // 11434 : Ollama de la machine ; 11436 : `llama-server` d'essai de
    // `scripts/test-llama.sh`.
    assert!(RESERVED_PORTS.contains(&11434));
    assert!(RESERVED_PORTS.contains(&11436));
    for previous in [Some(11434), Some(11436), None] {
        let port = pick_port(previous).unwrap();
        assert!(!RESERVED_PORTS.contains(&port), "{port}");
    }
    // Le port précédent est repris tant qu'il est libre. Un autre essai du
    // même processus peut prendre ce port entre deux lignes : dans ce cas
    // seulement, on recommence avec un autre.
    let mut proved = false;
    for _ in 0..20 {
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        if pick_port(Some(free)).unwrap() != free {
            continue;
        }
        let Ok(held) = TcpListener::bind((Ipv4Addr::LOCALHOST, free)) else {
            continue;
        };
        assert_ne!(pick_port(Some(free)).unwrap(), free);
        drop(held);
        proved = true;
        break;
    }
    assert!(proved, "aucun port libre repris en 20 essais");
}

/// Après SIGKILL, la récolte n'est attendue qu'un temps : un processus
/// bloqué dans le noyau ne fige pas ChatonLM (simulé par une fin jamais
/// signalée).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_wait_after_sigkill_is_bounded() {
    // SIGTERM ignoré (par le shell et son `sleep`) : seul SIGKILL l'arrête.
    let mut child = Command::new("sh")
        .args(["-c", "trap '' TERM; sleep 30"])
        .process_group(0)
        .spawn()
        .unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let (_never, mut exited) = oneshot::channel::<Option<ExitStatus>>();
    let started = Instant::now();
    let reaped = tokio::time::timeout(
        Duration::from_secs(10),
        terminate(
            child.id(),
            &mut exited,
            Duration::from_millis(100),
            Duration::from_millis(300),
        ),
    )
    .await
    .expect("terminate must give up");
    assert!(!reaped);
    assert!(started.elapsed() < Duration::from_secs(3));
    // SIGKILL a bien été envoyé au groupe.
    assert!(child.wait().unwrap().signal() == Some(libc::SIGKILL));
}

/// Lot L3 : un moteur de texte qui plante ne laisse pas de fichier `core`
/// (sa mémoire contient les conversations).
#[cfg(unix)]
#[test]
fn engines_leave_no_core_dump() {
    let mut command = Command::new("sh");
    command.args(["-c", "ulimit -c; ulimit -H -c"]);
    no_core_dump(&mut command);
    let output = command.output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "0\n0\n");
}
