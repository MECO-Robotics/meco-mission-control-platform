use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub account_id: String,
    pub auth_provider: String,
    pub email: String,
    pub name: String,
    pub picture: Option<String>,
    pub hosted_domain: String,
    pub role: String,
    pub task_subteam_ids: Vec<String>,
    #[serde(skip)]
    pub member_id: Option<String>,
    #[serde(skip)]
    pub is_public_demo: bool,
}

impl Identity {
    pub fn is_mentor(&self) -> bool {
        matches!(self.role.as_str(), "lead" | "mentor" | "admin")
    }
    pub fn is_admin(&self) -> bool {
        self.role == "admin"
    }
    pub(super) fn email(email: String, domain: &str) -> Self {
        Self {
            account_id: email.clone(),
            auth_provider: "email".into(),
            name: email.clone(),
            email,
            hosted_domain: domain.to_owned(),
            picture: None,
            role: "student".into(),
            task_subteam_ids: Vec::new(),
            member_id: None,
            is_public_demo: false,
        }
    }
    #[cfg(test)]
    pub fn test(role: &str, member_id: Option<&str>) -> Self {
        let mut user = Self::email(
            format!("{}@example.test", member_id.unwrap_or(role)),
            "example.test",
        );
        user.role = role.into();
        user.member_id = member_id.map(str::to_owned);
        user
    }
}
