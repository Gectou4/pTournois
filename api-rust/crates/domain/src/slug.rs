use deunicode::deunicode;

const LENGTH: usize = 60;

/// Adresse lisible tirée d'un nom : minuscules ASCII, chiffres et tirets.
#[must_use]
pub fn slug(name: &str) -> String {
    let ascii = deunicode(name).to_ascii_lowercase();
    let words: Vec<&str> = ascii.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();
    let mut slug = words.join("-");
    slug.truncate(LENGTH);
    slug.truncate(slug.trim_end_matches('-').len());
    if slug.is_empty() { "tournoi".to_owned() } else { slug }
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slugs_are_ascii() {
        assert_eq!(slug("Été 2026 : l'Œuf  d'or !"), "ete-2026-l-oeuf-d-or");
        assert_eq!(slug("!!!"), "tournoi");
        assert_eq!(slug(&format!("{} b", "a".repeat(59))), "a".repeat(59));
    }
}
