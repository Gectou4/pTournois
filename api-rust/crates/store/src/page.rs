use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::Refusal;
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Result;
use crate::error::Error;

/// Page demandée. Le curseur est la clé de tri de la dernière ligne rendue, en JSON et en base64.
#[derive(Clone, Debug)]
pub struct Paging {
    pub limit: u16,
    pub cursor: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

impl Paging {
    /// Une ligne de plus que la page : elle dit s'il y en a une suivante.
    pub(crate) fn rows(&self) -> i64 {
        i64::from(self.limit) + 1
    }

    pub(crate) fn after<K: DeserializeOwned>(&self) -> Result<Option<K>> {
        let Some(cursor) = &self.cursor else { return Ok(None) };
        let key = URL_SAFE_NO_PAD.decode(cursor).ok().and_then(|json| serde_json::from_slice(&json).ok());
        key.map(Some).ok_or_else(|| Refusal::field("/cursor", "Curseur illisible.").into())
    }

    pub(crate) fn page<T, K: Serialize>(&self, mut items: Vec<T>, key: impl Fn(&T) -> K) -> Result<Page<T>> {
        let more = items.len() > usize::from(self.limit);
        items.truncate(usize::from(self.limit));
        let next_cursor = match items.last() {
            Some(last) if more => Some(URL_SAFE_NO_PAD.encode(serde_json::to_vec(&key(last)).map_err(Error::corrupt)?)),
            _ => None,
        };
        Ok(Page { items, next_cursor })
    }
}

/// Motif `ILIKE` qui cherche ce texte tel quel.
pub(crate) fn pattern(text: Option<&str>) -> Option<String> {
    text.map(|text| {
        let escaped: String =
            text.chars().flat_map(|c| matches!(c, '%' | '_' | '\\').then_some('\\').into_iter().chain([c])).collect();
        format!("%{escaped}%")
    })
}

#[cfg(test)]
mod tests {
    use super::{Paging, pattern};

    #[test]
    fn a_cursor_gives_back_its_key() {
        let paging = Paging { limit: 2, cursor: None };
        let page = paging.page(vec![1, 2, 3], |n| (n.to_string(), *n)).unwrap();
        assert_eq!(page.items, [1, 2]);
        let next = Paging { limit: 2, cursor: page.next_cursor };
        assert_eq!(next.after::<(String, i32)>().unwrap(), Some(("2".to_owned(), 2)));
        assert!(next.after::<String>().is_err());
        assert_eq!(paging.page(vec![1, 2], |n| *n).unwrap().next_cursor, None);
    }

    #[test]
    fn wildcards_are_escaped() {
        assert_eq!(pattern(Some(r"50%_\")).unwrap(), r"%50\%\_\\%");
    }
}
