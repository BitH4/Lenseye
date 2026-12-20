//! Clasificación conservadora para ofrecer copias explícitas sin ejecutar contenido.
use std::net::IpAddr;

#[derive(Debug, PartialEq)]
pub struct Entity<'a> {
    pub kind: &'static str,
    pub value: &'a str,
}

pub fn identify(text: &str) -> Option<Entity<'_>> {
    let text = text.trim();
    if text.is_empty() || text.contains(['\r', '\n']) {
        return None;
    }
    let entity = |kind, value| Some(Entity { kind, value });
    if let Some(command) = text.strip_prefix("$ ").filter(|s| !s.is_empty()) {
        return entity("comando sin prompt", command);
    }
    if text.starts_with('/')
        || text.starts_with("~/")
        || text.starts_with("./")
        || text.starts_with("../")
    {
        return entity("ruta", text);
    }
    if text.parse::<IpAddr>().is_ok() {
        return entity("IP", text);
    }
    if text
        .chars()
        .all(|c| c.is_ascii_digit() || "+- ().".contains(c))
        && (7..=15).contains(&text.chars().filter(char::is_ascii_digit).count())
    {
        return entity("teléfono", text);
    }
    if text.contains(char::is_whitespace) {
        if text.split_whitespace().next().is_some_and(|s| {
            matches!(
                s,
                "cargo"
                    | "git"
                    | "sudo"
                    | "apt"
                    | "python3"
                    | "ls"
                    | "grep"
                    | "cd"
                    | "curl"
                    | "ssh"
                    | "bash"
            )
        }) {
            return entity("comando", text);
        }
        return None;
    }
    if ["https://", "http://", "www."]
        .iter()
        .any(|p| text.strip_prefix(p).is_some_and(|s| !s.is_empty()))
    {
        return entity("URL", text);
    }
    if let Some((user, domain)) = text.split_once('@')
        && !user.is_empty()
        && domain.contains('.')
        && !domain.contains('@')
    {
        return entity("correo", text);
    }
    if (text.contains('_') || text.contains("::"))
        && text
            .chars()
            .all(|c| c.is_alphanumeric() || "_:".contains(c))
    {
        return entity("identificador", text);
    }
    None
}

#[test]
fn literal_actions() {
    for (sample, kind) in [
        ("https://example.org/a?b", "URL"),
        ("a@b.es", "correo"),
        ("::1", "IP"),
        ("192.0.2.1", "IP"),
        ("/tmp/a b", "ruta"),
        ("+34 123 456 789", "teléfono"),
        ("git status", "comando"),
        ("std::fs", "identificador"),
    ] {
        assert_eq!(
            identify(sample),
            Some(Entity {
                kind,
                value: sample
            })
        );
    }
    assert_eq!(identify("$ git status").unwrap().value, "git status");
    assert!(identify("texto\nnormal").is_none());
}
