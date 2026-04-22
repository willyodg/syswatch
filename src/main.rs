use std::fmt;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use sysinfo::System;

#[derive(Debug, Clone)]
struct CpuInfo {
    brand: String,
    usage_percent: f32,
    cores: usize,
}

#[derive(Debug, Clone)]
struct MemInfo {
    total_mb: u64,
    used_mb: u64,
    free_mb: u64,
}

#[derive(Debug, Clone)]
struct ProcessInfo {
    pid: u32,
    name: String,
    cpu_percent: f32,
    memory_mb: u64,
}

#[derive(Debug, Clone)]
struct SystemSnapshot {
    cpu: CpuInfo,
    memory: MemInfo,
    processes: Vec<ProcessInfo>,
}

#[derive(Debug)]
enum AppError {
    EmptyProcessList,
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::EmptyProcessList => write!(f, "Aucun processus trouvé."),
        }
    }
}

impl fmt::Display for CpuInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "=== CPU ===")?;
        writeln!(f, "Marque        : {}", self.brand)?;
        writeln!(f, "Utilisation   : {:.1}%", self.usage_percent)?;
        writeln!(f, "Cœurs         : {}", self.cores)
    }
}

impl fmt::Display for MemInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "=== MÉMOIRE ===")?;
        writeln!(f, "Total         : {} MB", self.total_mb)?;
        writeln!(f, "Utilisée      : {} MB", self.used_mb)?;
        writeln!(f, "Libre         : {} MB", self.free_mb)
    }
}

impl fmt::Display for ProcessInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:<8} | {:<25} | {:>6.1}% | {:>8} MB",
            self.pid, self.name, self.cpu_percent, self.memory_mb
        )
    }
}

impl fmt::Display for SystemSnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.cpu)?;
        writeln!(f, "{}", self.memory)?;
        writeln!(f, "=== PROCESSUS (Top 5 CPU) ===")?;
        writeln!(f, "{:<8} | {:<25} | {:<8} | {:<10}", "PID", "Nom", "CPU", "Mémoire")?;
        writeln!(f, "------------------------------------------------------------------")?;
        for process in &self.processes {
            writeln!(f, "{}", process)?;
        }
        Ok(())
    }
}

fn collect_snapshot() -> Result<SystemSnapshot, AppError> {
    let mut system = System::new_all();
    system.refresh_all();

    let cpu = CpuInfo {
        brand: system
            .cpus()
            .first()
            .map(|cpu| cpu.brand().to_string())
            .unwrap_or_else(|| "Inconnu".to_string()),
        usage_percent: system.global_cpu_usage(),
        cores: system.cpus().len(),
    };

    let memory = MemInfo {
        total_mb: system.total_memory() / 1024 / 1024,
        used_mb: system.used_memory() / 1024 / 1024,
        free_mb: system.free_memory() / 1024 / 1024,
    };

    let mut processes: Vec<ProcessInfo> = system
        .processes()
        .iter()
        .map(|(pid, process)| ProcessInfo {
            pid: pid.as_u32(),
            name: process.name().to_string_lossy().into_owned(),
            cpu_percent: process.cpu_usage(),
            memory_mb: process.memory() / 1024 / 1024,
        })
        .collect();

    if processes.is_empty() {
        return Err(AppError::EmptyProcessList);
    }

    processes.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    processes.truncate(5);

    Ok(SystemSnapshot {
        cpu,
        memory,
        processes,
    })
}

fn format_response(snapshot: &SystemSnapshot, command: &str) -> String {
    match command.trim().to_lowercase().as_str() {
        "cpu" => format!(
            "=== CPU ===\nMarque      : {}\nUtilisation : {:.1}%\nCœurs       : {}\n",
            snapshot.cpu.brand, snapshot.cpu.usage_percent, snapshot.cpu.cores
        ),
        "mem" => {
            let used_bar = "#".repeat((snapshot.memory.used_mb / 500) as usize);
            let free_bar = "-".repeat((snapshot.memory.free_mb / 500) as usize);
            format!(
                "=== MÉMOIRE ===\nTotal    : {} MB\nUtilisée : {} MB\nLibre    : {} MB\n[{}{}]\n",
                snapshot.memory.total_mb,
                snapshot.memory.used_mb,
                snapshot.memory.free_mb,
                used_bar,
                free_bar
            )
        }
        "ps" => {
            let mut output = String::from("=== PROCESSUS (Top 5 CPU) ===\n");
            output.push_str(&format!(
                "{:<8} | {:<25} | {:<8} | {:<10}\n",
                "PID", "Nom", "CPU", "Mémoire"
            ));
            output.push_str("------------------------------------------------------------------\n");
            for process in &snapshot.processes {
                output.push_str(&format!("{}\n", process));
            }
            output
        }
        "all" => format!(
            "{}\n{}\n{}",
            format_response(snapshot, "cpu"),
            format_response(snapshot, "mem"),
            format_response(snapshot, "ps")
        ),
        "help" => String::from(
            "Commandes disponibles:\n\
             - cpu  : afficher les informations CPU\n\
             - mem  : afficher les informations mémoire\n\
             - ps   : afficher le top 5 des processus\n\
             - all  : afficher toutes les informations\n\
             - help : afficher cette aide\n\
             - quit : quitter la session\n",
        ),
        "quit" => String::from("Déconnexion du client...\n"),
        _ => String::from("Commande inconnue. Tape 'help' pour voir les commandes disponibles.\n"),
    }
}

fn handle_client(mut stream: TcpStream, shared_snapshot: Arc<Mutex<SystemSnapshot>>) {
    let mut buffer = [0u8; 512];

    loop {
        let bytes_read = match stream.read(&mut buffer) {
            Ok(0) => return,
            Ok(n) => n,
            Err(_) => return,
        };

        let command = String::from_utf8_lossy(&buffer[..bytes_read]).to_string();
        let snapshot = shared_snapshot.lock().unwrap().clone();
        let response = format_response(&snapshot, &command);

        if stream.write_all(response.as_bytes()).is_err() {
            return;
        }

        if command.trim().eq_ignore_ascii_case("quit") {
            return;
        }
    }
}

fn main() {
    let initial_snapshot = collect_snapshot().unwrap_or_else(|_| SystemSnapshot {
        cpu: CpuInfo {
            brand: "Inconnu".to_string(),
            usage_percent: 0.0,
            cores: 0,
        },
        memory: MemInfo {
            total_mb: 0,
            used_mb: 0,
            free_mb: 0,
        },
        processes: vec![],
    });

    let shared_snapshot = Arc::new(Mutex::new(initial_snapshot));
    let updater_snapshot = Arc::clone(&shared_snapshot);

    thread::spawn(move || loop {
        if let Ok(new_snapshot) = collect_snapshot() {
            if let Ok(mut snapshot) = updater_snapshot.lock() {
                *snapshot = new_snapshot;
            }
        }
        thread::sleep(Duration::from_secs(5));
    });

    let listener = TcpListener::bind("127.0.0.1:7878").expect("Impossible de démarrer le serveur");
    println!("SysWatch écoute sur 127.0.0.1:7878");

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let snapshot = Arc::clone(&shared_snapshot);
                thread::spawn(move || {
                    handle_client(stream, snapshot);
                });
            }
            Err(e) => eprintln!("Erreur de connexion : {}", e),
        }
    }
}