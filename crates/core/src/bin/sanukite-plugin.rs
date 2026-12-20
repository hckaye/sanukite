use std::io::{self, Read};
fn main() -> anyhow::Result<()> {
    let (source, command, selection): (String, String, String) =
        serde_json::from_reader(io::stdin().lock().take(16 * 1024 * 1024))?;
    let result = sanukite::evaluate(&source, &command, &selection)?;
    serde_json::to_writer(io::stdout().lock(), &result)?;
    Ok(())
}
