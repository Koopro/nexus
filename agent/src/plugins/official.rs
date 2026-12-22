//! Packages that ship inside Nexus. They are part of the binary, so they are as trusted as
//! Nexus itself; an admin still approves each one before it can do anything.

pub const ALL: &[(&str, &str)] = &[
    ("home-assistant", include_str!("../../plugins/home-assistant.json")),
    ("jellyfin", include_str!("../../plugins/jellyfin.json")),
];

pub fn get(id: &str) -> Option<&'static str> {
    ALL.iter().find(|(i, _)| *i == id).map(|(_, t)| *t)
}
