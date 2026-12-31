/// A zone, as POSIX writes it, where the clock now reads between noon and one.
pub fn zone() -> String {
    let hour = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 3600 % 24;
    let ahead = (12 - hour as i64 + 36) % 24 - 12;
    // A POSIX zone counts west of Greenwich as positive.
    format!("LUM{}", -ahead)
}
