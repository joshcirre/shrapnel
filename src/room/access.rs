//! A local-only demo can emulate separate participants. Networked hosts
//! accept bearer credentials provisioned out of band. Neither API messages
//! nor the shared database carry keys or select a role.
use super::*;
use crate::runtime::both_ends;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    id: String,
    role: Role,
    key: String,
    #[serde(default)]
    can_export: bool,
}

pub struct Access {
    members: Vec<(Actor, [u8; 32])>,
    exporters: Names,
}

impl Access {
    pub fn keyed(config: &str) -> Result<Self> {
        let entries: Vec<Member> = serde_json::from_str(config).map_err(|_| {
            anyhow::anyhow!("Expected a JSON list of members with id, role and key.")
        })?;
        ensure!(
            !entries.is_empty() && entries.len() <= 128,
            "Configure 1 to 128 participants."
        );
        let mut ids = Names::new();
        let mut digests = std::collections::BTreeSet::new();
        let mut members = vec![];
        let mut exporters = Names::new();
        for member in entries {
            ensure!(
                valid_name(&member.id) && ids.insert(member.id.to_ascii_lowercase()),
                "Use unique participant IDs with 1 to 48 letters, digits, dots, underscores or dashes."
            );
            ensure!(
                (32..=256).contains(&member.key.len())
                    && member.key.bytes().all(|c| c.is_ascii_graphic()),
                "Use independent random participant keys of 32 to 256 printable ASCII characters."
            );
            let key: [u8; 32] = Sha256::digest(member.key.as_bytes()).into();
            ensure!(
                digests.insert(key),
                "Each participant needs a distinct key."
            );
            if member.can_export {
                ensure!(
                    member.role == Role::Reviewer,
                    "Only a reviewer can be granted recording downloads."
                );
                exporters.insert(member.id.clone());
            }
            members.push((
                Actor {
                    id: member.id,
                    role: member.role,
                },
                key,
            ));
        }
        ensure!(
            members.iter().any(|(a, _)| a.role == Role::Reviewer),
            "Configure at least one reviewer."
        );
        Ok(Self { members, exporters })
    }

    #[cfg(feature = "native")]
    pub fn local_demo() -> Self {
        Self {
            members: vec![],
            exporters: Names::new(),
        }
    }

    pub fn demo(&self) -> bool {
        self.members.is_empty()
    }

    /// Keep administrative permissions out of Actor. Rotating a key or
    /// revoking downloads must never change an existing replay digest.
    fn can_export(&self, actor: &Actor) -> bool {
        actor.role == Role::Reviewer && (self.demo() || self.exporters.contains(&actor.id))
    }

    /// `most` is how many bytes the program takes, see [`App::max_request`].
    pub fn request(
        &self,
        actor: &Actor,
        bytes: &[u8],
        most: usize,
    ) -> std::result::Result<Request, Reply> {
        let mut input = parse_within(bytes, most)?;
        if let Request::Recording { authorized, .. } = &mut input {
            *authorized = self.can_export(actor);
        }
        Ok(input)
    }

    /// Advertise the control only in complete browser views. The request
    /// gate above independently checks each page of the download. A reason is as
    /// short as everybody else will see it.
    pub fn present(&self, actor: &Actor, mut reply: Reply) -> Reply {
        if let Some(Value::String(reason)) = reply.body.get_mut("error") {
            *reason = both_ends(reason);
        }
        if reply.body.get("elements").is_some() && self.can_export(actor) {
            reply.body["can_export"] = json!(true);
        }
        reply
    }

    pub fn authenticate(&self, authorization: &str) -> Option<Actor> {
        if self.demo() {
            let (id, role) = match authorization {
                "Demo lead" => ("Lead", Role::Reviewer),
                "Demo teammate" => ("Maya", Role::Reviewer),
                "Demo agent" => ("Demo-agent", Role::Agent),
                "Demo observer" => ("Observer", Role::Observer),
                _ => return None,
            };
            return Some(Actor {
                id: id.to_owned(),
                role,
            });
        }
        let token = authorization.strip_prefix("Bearer ")?;
        if token.len() > 256 {
            return None;
        }
        let input: [u8; 32] = Sha256::digest(token.as_bytes()).into();
        let mut matched = None;
        for (actor, known) in &self.members {
            if bool::from(known.ct_eq(&input)) {
                matched = Some(actor.clone());
            }
        }
        matched
    }
}
