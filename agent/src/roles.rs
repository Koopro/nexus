//! Which role a request needs. Checked once per request in `auth::require_auth`, for the hub's
//! own API and for calls the hub forwards to a machine (`/api/nodes/{id}/...`), which are
//! judged by the agent path they reach.

use axum::http::Method;

use crate::users::Role;

/// `/api/nodes/{id}/x` and `/api/v1/x` both name agent path `/api/v1/x`.
pub fn agent_path(path: &str) -> Option<String> {
    if path.starts_with("/api/v1/") {
        return Some(path.to_owned());
    }
    let rest = path.strip_prefix("/api/nodes/")?;
    let (_, rest) = rest.split_once('/')?;
    (!rest.is_empty()).then(|| format!("/api/v1/{rest}"))
}

fn is_read(m: &Method) -> bool {
    matches!(*m, Method::GET | Method::HEAD)
}

/// The least role that may make this request. `None`: any signed-in person
/// (their own account, signing out).
pub fn required(method: &Method, path: &str) -> Option<Role> {
    // Everyone signs up their own phone.
    if path.starts_with("/api/account")
        || path == "/api/push"
        || path.starts_with("/api/push/")
        || path.starts_with("/api/auth/")
    {
        return None;
    }
    if path.starts_with("/api/users")
        || path.starts_with("/api/keys")
        || path.starts_with("/api/audit")
        || path == "/api/setup/guide"
    {
        return Some(Role::Admin);
    }
    if path == "/api/database-browser" || path.starts_with("/api/database-browser/") {
        return Some(Role::Admin);
    }
    // Adding and removing machines (the routes without a forwarded path).
    if path == "/api/nodes" || (path.starts_with("/api/nodes/") && agent_path(path).is_none()) {
        return Some(if is_read(method) { Role::Viewer } else { Role::Admin });
    }
    if path == "/api/cron-checks" || path.starts_with("/api/cron-checks/") {
        return Some(if is_read(method) { Role::Viewer } else { Role::Admin });
    }
    // Notification channels hold webhook URLs, tokens and mail passwords (the list shows
    // them redacted).
    if path.starts_with("/api/notifiers") {
        return Some(if is_read(method) { Role::Viewer } else { Role::Admin });
    }
    // Decides when machines are turned off.
    if path.starts_with("/api/ups") {
        return Some(if is_read(method) { Role::Viewer } else { Role::Admin });
    }
    // Backup plans read and write any file as the user Nexus runs as and hold share and SSH
    // passwords. Running one is an operator's job.
    if let Some(rest) = path.strip_prefix("/api/backups") {
        return Some(if is_read(method) {
            Role::Viewer
        } else if rest.ends_with("/run") {
            Role::Operator
        } else {
            Role::Admin
        });
    }
    // Only needed to install plugins; asking makes the hub go online.
    if path == "/api/plugin-catalog" {
        return Some(Role::Admin);
    }
    // Installing a new Nexus replaces the program that runs as root on every machine.
    if path == "/api/update/apply" || path.starts_with("/api/update/holds/") {
        return Some(Role::Admin);
    }
    if path == "/api/dashboard/ping" {
        return Some(Role::Viewer);
    }

    if let Some(p) = agent_path(path) {
        // A root shell on the machine.
        if p == "/api/v1/shell" {
            return Some(Role::Admin);
        }
        // Installs Tailscale and shows its sign-in link.
        if p == "/api/v1/remote" {
            return Some(Role::Admin);
        }
        // Making and restoring archives: the hub's backup plans call these.
        if p.starts_with("/api/v1/backup/") {
            return Some(Role::Admin);
        }
        // Only the hub's rollout sends archives (with the agent token); never from the panel.
        if p.starts_with("/api/v1/update/") {
            return Some(Role::Admin);
        }
        // Optional Dashboard import and outbound Docker Hub discovery are for Docker operators.
        if p == "/api/v1/dashboard-apps/homepage" {
            return Some(Role::Operator);
        }
        if matches!(p.as_str(), "/api/v1/images/discovery" | "/api/v1/images/discovery/tags") {
            return Some(Role::Operator);
        }
        // Folder names and free ports, for whoever may install apps.
        if p.starts_with("/api/v1/apps/") {
            return Some(Role::Operator);
        }
        // Registry logins hold passwords.
        if p.starts_with("/api/v1/registries") {
            return Some(Role::Admin);
        }
        // Plugins: viewers look, operators press change buttons, admins install, connect,
        // edit settings forms and press admin buttons. The agent checks each action's risk
        // against the route it came in on.
        if let Some(rest) = p.strip_prefix("/api/v1/plugins") {
            let parts: Vec<&str> = rest.split('/').collect();
            let operator = !is_read(method) && parts.len() == 5 && parts[1] == "connections" && parts[3] == "run";
            return Some(if rest.contains("/forms/") {
                Role::Admin
            } else if is_read(method) {
                Role::Viewer
            } else if operator {
                Role::Operator
            } else {
                Role::Admin
            });
        }
        // A shell inside a container.
        if p.starts_with("/api/v1/containers/") && p.ends_with("/exec") {
            return Some(Role::Operator);
        }
    }

    Some(if is_read(method) { Role::Viewer } else { Role::Operator })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(m: Method, p: &str) -> Option<Role> {
        required(&m, p)
    }

    #[test]
    fn agent_paths() {
        assert_eq!(
            agent_path("/api/nodes/pi/containers").as_deref(),
            Some("/api/v1/containers")
        );
        assert_eq!(agent_path("/api/v1/system").as_deref(), Some("/api/v1/system"));
        assert_eq!(agent_path("/api/nodes/pi"), None);
        assert_eq!(agent_path("/api/nodes/pi/"), None);
        assert_eq!(agent_path("/api/dashboard"), None);
    }

    #[test]
    fn roles_per_route() {
        use Role::*;
        assert_eq!(r(Method::GET, "/api/nodes/pi/system"), Some(Viewer));
        assert_eq!(r(Method::POST, "/api/nodes/pi/containers/x/restart"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/nodes/pi/containers/x/exec"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/nodes/pi/shell"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/v1/shell"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/nodes"), Some(Admin));
        assert_eq!(r(Method::DELETE, "/api/nodes/pi"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/nodes"), Some(Viewer));
        assert_eq!(r(Method::POST, "/api/nodes/invite"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/nodes/pi/apps/folders"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/v1/apps/port"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/nodes/local/remote"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/v1/remote"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/users"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/audit"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/keys"), Some(Admin));
        assert_eq!(r(Method::DELETE, "/api/keys/x"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/v1/services/x/restart"), Some(Operator));
        assert_eq!(r(Method::POST, "/api/account/password"), None);
        assert_eq!(r(Method::POST, "/api/auth/logout"), None);
        assert_eq!(r(Method::DELETE, "/api/push/x"), None);
        assert_eq!(r(Method::GET, "/api/nodes/local/registries"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/nodes/local/images/discovery"), Some(Operator));
        assert_eq!(
            r(Method::GET, "/api/nodes/local/dashboard-apps/homepage"),
            Some(Operator)
        );
        assert_eq!(r(Method::HEAD, "/api/v1/dashboard-apps/homepage"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/v1/images/discovery/tags"), Some(Operator));
        assert_eq!(r(Method::POST, "/api/dashboard/ping"), Some(Viewer));
        assert_eq!(r(Method::PUT, "/api/dashboard"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/notifiers"), Some(Viewer));
        assert_eq!(r(Method::POST, "/api/notifiers"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/monitors"), Some(Operator));
        assert_eq!(r(Method::GET, "/api/ups"), Some(Viewer));
        assert_eq!(r(Method::PUT, "/api/ups"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/ups/test"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/nodes/pi/plugins"), Some(Viewer));
        assert_eq!(
            r(Method::GET, "/api/nodes/pi/plugins/connections/c1/pages/server"),
            Some(Viewer)
        );
        assert_eq!(
            r(Method::POST, "/api/nodes/pi/plugins/connections/c1/run/scan"),
            Some(Operator)
        );
        assert_eq!(
            r(Method::POST, "/api/nodes/pi/plugins/connections/c1/admin/restart"),
            Some(Admin)
        );
        assert_eq!(
            r(Method::GET, "/api/nodes/pi/plugins/connections/c1/forms/general"),
            Some(Admin)
        );
        assert_eq!(r(Method::POST, "/api/v1/plugins/packages"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/v1/plugins/review"), Some(Admin));
        assert_eq!(r(Method::PUT, "/api/v1/plugins/connections/c1"), Some(Admin));
        // A crafted path can't reach an admin route through the operator rule.
        assert_eq!(
            r(Method::POST, "/api/v1/plugins/connections/run/admin/restart"),
            Some(Admin)
        );
        assert_eq!(r(Method::GET, "/api/backups/x/archives"), Some(Viewer));
        assert_eq!(r(Method::POST, "/api/backups/x/run"), Some(Operator));
        assert_eq!(r(Method::POST, "/api/backups/x/restore"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/backups/x/restore-drill"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/backups/test"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/nodes/pi/backup/restore"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/update"), Some(Viewer));
        assert_eq!(r(Method::GET, "/api/plugin-catalog"), Some(Admin));
        assert_eq!(r(Method::GET, "/api/v1/plugins/summary"), Some(Viewer));
        assert_eq!(r(Method::PUT, "/api/report"), Some(Operator));
        assert_eq!(r(Method::POST, "/api/update/check"), Some(Operator));
        assert_eq!(r(Method::POST, "/api/update/apply"), Some(Admin));
        assert_eq!(r(Method::PUT, "/api/update/holds/pi"), Some(Admin));
        assert_eq!(r(Method::POST, "/api/nodes/pi/update/install"), Some(Admin));
    }
}
