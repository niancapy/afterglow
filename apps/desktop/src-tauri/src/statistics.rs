use crate::Library;
use afterglow_store::statistics::{Statistics, read_statistics};
use tauri::State;

#[tauri::command(async)]
pub(crate) fn get_statistics(library: State<Library>, year: i16, category: Option<&str>, time_zone: Option<&str>) -> Result<Statistics, String> {
    let mut snapshot = library.catalog().map_err(|error| error.to_string())?;
    read_statistics(&mut snapshot.db, year, category, time_zone.unwrap_or("Asia/Shanghai"))
        .map_err(|error| error.to_string())
}
