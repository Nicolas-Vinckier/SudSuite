//! Programme complet de SudSuite.
//!
//! ```text
//! sudsuite                      menu principal
//! sudsuite media                menu de SudMedia
//! sudsuite media weight ...     lance directement un outil
//! sudsuite --list               liste les catégories
//! ```

fn main() -> std::process::ExitCode {
    sudsuite::sudsuite()
}
