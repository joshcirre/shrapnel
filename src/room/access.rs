//! A local-only demo can emulate separate members. Networked hosts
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

/// Whoever has this role with `serve --demo`. There are two reviewers.
pub(super) fn demo(role: Role, second: bool) -> Actor {
    let id = match role {
        Role::Reviewer if second => "Maya",
        Role::Reviewer => "Lead",
        Role::Agent => "Demo-agent",
        Role::Observer => "Observer",
        Role::Device => "Device",
    };
    Actor {
        id: id.to_owned(),
        role,
    }
}

impl Access {
    pub fn keyed(config: &str) -> Result<Self> {
        let entries: Vec<Member> = serde_json::from_str(config).map_err(|_| {
            anyhow::anyhow!(
                "Expected a JSON list of members with id, role and key. `frag keys --out members.json Ana Ben` writes one."
            )
        })?;
        ensure!(
            !entries.is_empty() && entries.len() <= 128,
            "There can be 1 to 128 members."
        );
        let mut ids = Names::new();
        let mut digests = std::collections::BTreeSet::new();
        let mut members = vec![];
        let mut exporters = Names::new();
        for member in entries {
            ensure!(
                is_person(&member.id),
                "The name of a member has 1 to 60 letters, without a space at either end."
            );
            ensure!(
                ids.insert(member.id.to_lowercase()),
                "Two members are called {}. Capitals make no difference.",
                member.id
            );
            ensure!(
                (32..=256).contains(&member.key.len())
                    && member.key.bytes().all(|c| c.is_ascii_graphic()),
                "The key of {} has to be 32 to 256 plain letters, digits and signs, without spaces.",
                member.id
            );
            let key: [u8; 32] = Sha256::digest(member.key.as_bytes()).into();
            ensure!(
                digests.insert(key),
                "Two members have the same key. Give each one of their own."
            );
            if member.can_export {
                ensure!(
                    member.role == Role::Reviewer,
                    "Only a reviewer can have can_export."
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
            "At least one member has to be a reviewer, who can use the whole app."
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

    /// Everybody who has a page. In a demo those are the two people.
    pub fn people(&self) -> Vec<Actor> {
        if self.demo() {
            return [false, true]
                .map(|second| demo(Role::Reviewer, second))
                .into();
        }
        let all = self.members.iter().map(|(who, _)| who.clone());
        all.filter(|who| who.role != Role::Device).collect()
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
            let (role, second) = match authorization {
                "Demo lead" => (Role::Reviewer, false),
                "Demo teammate" => (Role::Reviewer, true),
                "Demo agent" => (Role::Agent, false),
                "Demo observer" => (Role::Observer, false),
                "Demo device" => (Role::Device, false),
                _ => return None,
            };
            return Some(demo(role, second));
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
