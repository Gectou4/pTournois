//! Une fonction par opération du contrat.
//!
//! L'ordre des contrôles est partout le même : la ressource existe (`404`), la personne a le droit
//! (`403`), le corps est valide (`422`), la version est à jour (`412`), puis l'état convient (`409`).

pub mod accounts;
pub mod challenges;
pub mod entries;
pub mod games;
pub mod invitations;
pub mod matches;
pub mod players;
pub mod presets;
pub mod session;
pub mod stages;
pub mod teams;
pub mod tournaments;
