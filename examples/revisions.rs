//! Repeatedly revise a proposal that depends on every row. Use /usr/bin/time
//! to measure peak resident memory. The digest also checks semantic parity.
use serde_json::json;
use shrapnel::{
    language::compile,
    room::{Actor, App, Journal, Pick, Request, Role},
};
use std::time::Instant;

const PROGRAM: &str = r#"workspace Report {
  table events { id: Int, account: Text, customer: Bool }
  table reports { id: Int, customers: Int, minutes: Int }
  expose agent
  proposal update(minutes: Int) needs events.read, reports.write {
    reports.update(1, customers: events.count(customer: true), minutes: minutes)
  }
  screen "Report" needs reports.read {
    let status = reports.get(1)
    metric "Affected" status.customers
    audience agent { form "Update" -> update { field minutes "Follow up" } }
  }
}"#;

fn main() {
    const ROWS: usize = 1000;
    const REVISIONS: usize = 150;
    let events = (1..=ROWS)
        .map(|id| {
            json!({
                "id":id,"account":format!("Customer {id}"),"customer": id%5 > 0
            })
        })
        .collect::<Vec<_>>();
    let seed = json!({"events":events,"reports":[{"id":1,"customers":0,"minutes":0}]}).to_string();
    let program = compile(PROGRAM).unwrap();
    let grants = program.grants();
    let state = program.seed(&seed).unwrap();
    let app = App::new(program, state, grants).unwrap();
    let mut history = Journal::new(&app);
    let agent = Actor {
        id: "Responder".into(),
        role: Role::Agent,
    };
    let lead = Actor {
        id: "Lead".into(),
        role: Role::Reviewer,
    };
    let start = Instant::now();
    for at in 0..REVISIONS {
        let request = Request::Propose {
            room: "main".into(),
            at,
            choice: Pick::Number(1),
            fields: [("minutes".into(), json!(5 + at % 10))]
                .into_iter()
                .collect(),
            offer: None,
        };
        let reply = history.dispatch(&app, &agent, request, |_| Ok(()));
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.body["revision"], at + 1);
    }
    let elapsed = start.elapsed();
    for at in [1, REVISIONS / 2, REVISIONS] {
        let view = Request::View {
            room: "main".into(),
            at: Some(at),
            since: None,
            brief: true,
            have: None,
        };
        let reply = history.dispatch(&app, &lead, view, |_| unreachable!());
        let review = &reply.body["reviews"][0];
        assert_eq!(review["id"], at);
        assert_eq!(review["status"], "ready");
        assert_eq!(review["changes"][0]["to"], 800);
    }
    println!(
        "{}",
        json!({"rows":ROWS,"revisions":REVISIONS,"elapsed_us":elapsed.as_micros(),
        "digest":history.last_hash(&app)})
    );
}
