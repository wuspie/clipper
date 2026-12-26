//! The language Clipper speaks: the one of Windows or the one chosen in the settings. What it says
//! is in `text.rs`.

/// In the order of the columns of `text.rs`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lang {
    En,
    Ru,
    Es,
    Pt,
    De,
}

/// Each with its tag, as in the settings, and its own name.
pub const ALL: [(Lang, &str, &str); 5] =
    [(Lang::En, "en", "English"), (Lang::Ru, "ru", "Русский"), (Lang::Es, "es", "Español"), (Lang::Pt, "pt-BR", "Português (Brasil)"), (Lang::De, "de", "Deutsch")];

/// `pt-BR` as `pt`.
fn base(tag: &str) -> String {
    tag.split(['-', '_']).next().unwrap_or_default().to_lowercase()
}

/// The language of a tag. The country is of no matter: `pt-PT` and `es-MX` are understood too.
fn find(tag: &str) -> Option<Lang> {
    ALL.iter().find(|l| base(l.1) == base(tag)).map(|l| l.0)
}

/// The first of `preferred` that Clipper speaks, or else English.
fn first(preferred: &[String]) -> Lang {
    preferred.iter().find_map(|t| find(t)).unwrap_or(Lang::En)
}

#[cfg(not(test))]
mod state {
    use super::Lang;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    static CURRENT: AtomicUsize = AtomicUsize::new(0);

    pub fn get() -> Lang {
        super::ALL[CURRENT.load(Relaxed)].0
    }

    pub fn set(lang: Lang) {
        CURRENT.store(lang as usize, Relaxed);
    }

    pub fn system() -> Lang {
        super::first(&cpui::preferred_languages())
    }
}

/// Tests run side by side, each with a language of its own, and Russian whatever the system has.
#[cfg(test)]
mod state {
    use super::Lang;
    use std::cell::Cell;

    thread_local!(static CURRENT: Cell<Lang> = const { Cell::new(Lang::Ru) });

    pub fn get() -> Lang {
        CURRENT.get()
    }

    pub fn set(lang: Lang) {
        CURRENT.set(lang);
    }

    pub fn system() -> Lang {
        Lang::Ru
    }
}

pub use state::get as current;

/// Speaks the language of `tag`, or that of the system if it is empty or not known.
pub fn choose(tag: &str) {
    state::set(find(tag).unwrap_or_else(state::system));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_is_found_by_its_tag() {
        assert!(ALL.iter().enumerate().all(|(i, l)| l.0 as usize == i && find(l.1) == Some(l.0)));
        assert_eq!([find("pt-PT"), find("ES_mx"), find("zh-CN"), find("")], [Some(Lang::Pt), Some(Lang::Es), None, None]);
        assert_eq!(first(&["ja".into(), "de-AT".into(), "en".into()]), Lang::De);
        assert_eq!(first(&["ja".into()]), Lang::En);
    }
}
