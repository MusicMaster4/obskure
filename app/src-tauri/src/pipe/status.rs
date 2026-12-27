//! The `BrowserStatus` of `app/src/lib/api.ts`.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Browser {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub last_seen: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pending {
    pub browser: String,
    pub code: String,
    pub expires_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowserStatus {
    pub browsers: Vec<Browser>,
    pub extension_path: String,
    pub extension_version: String,
    pub pending: Option<Pending>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_matches_api() {
        let status = BrowserStatus {
            browsers: vec![Browser {
                id: "a".into(),
                name: "Chrome".into(),
                connected: true,
                last_seen: None,
            }],
            extension_path: r"C:\x".into(),
            extension_version: "1.0.4".into(),
            pending: Some(Pending {
                browser: "Edge".into(),
                code: "123 456".into(),
                expires_at: 5,
            }),
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            serde_json::json!({
                "browsers": [{"id": "a", "name": "Chrome", "connected": true, "lastSeen": null}],
                "extensionPath": r"C:\x", "extensionVersion": "1.0.4",
                "pending": {"browser": "Edge", "code": "123 456", "expiresAt": 5}
            })
        );
    }
}
