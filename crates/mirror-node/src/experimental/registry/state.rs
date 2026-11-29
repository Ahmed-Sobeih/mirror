use std::collections::BTreeSet;

use mirror_chain::v2::ChainV2;
use serde::{Deserialize, Serialize};

use super::{
    Accommodation, Answer, Capture, Id, RegistryResult, Request, capture::Comparison, random_id,
};

const DAY: u64 = 86_400;
pub const DEFAULT_PERIOD_DAYS: u16 = 180;

fn default_period_seconds() -> u64 {
    u64::from(DEFAULT_PERIOD_DAYS) * DAY
}
const MONTH: u64 = 30 * DAY;
const ASSIGNMENT_LIFETIME: u64 = 30 * DAY;
const MAX_PEOPLE: usize = 2_048;
const MAX_CASES: usize = 16_384;
const MAX_CASE_ASSIGNMENTS: usize = 32;

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClockMode {
    Realtime,
    Controlled,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BootstrapCapture {
    pub seed_index: u32,
    pub city: String,
    pub capture: Capture,
}

/// Validate the operator-supervised seed capture set before publishing genesis.
pub fn check_bootstrap(captures: &[BootstrapCapture], seeds: usize) -> RegistryResult<()> {
    if seeds == 0 || captures.len() != seeds {
        return Err("provide one protected capture per bootstrap human".into());
    }
    let mut indices = BTreeSet::new();
    for (position, input) in captures.iter().enumerate() {
        if input.seed_index as usize >= seeds || !indices.insert(input.seed_index) {
            return Err("missing or repeated bootstrap seed index".into());
        }
        city(&input.city)?;
        if !input.capture.complete()
            || captures[..position]
                .iter()
                .any(|earlier| input.capture.compare(&earlier.capture) != Comparison::Distinct)
        {
            return Err("bootstrap capture needs independent review before initialization".into());
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
enum Status {
    Pending,
    Confirmed,
    Duplicate(Id),
}

#[derive(Deserialize, Serialize)]
struct Person {
    id: Id,
    key: Id,
    prior_keys: Vec<Id>,
    city: String,
    accommodation: Option<Accommodation>,
    capture: Option<Capture>,
    status: Status,
    enrollment_note: String,
    points: i16,
    suspensions: u32,
    suspended_until: u64,
    suspension_review: bool,
    last_verified: u64,
}

impl Person {
    fn new(id: Id, key: Id, city: String, accommodation: Option<Accommodation>) -> Self {
        Self {
            id,
            key,
            prior_keys: Vec::new(),
            city,
            accommodation,
            capture: None,
            status: Status::Pending,
            enrollment_note: "awaiting_supervised_capture".into(),
            points: 0,
            suspensions: 0,
            suspended_until: 0,
            suspension_review: false,
            last_verified: 0,
        }
    }

    fn eligible(&self, now: u64) -> bool {
        self.status == Status::Confirmed && now >= self.suspended_until
    }

    fn band(&self) -> u16 {
        match self.points {
            2.. => 11_000,
            1 => 10_500,
            0 => 10_000,
            -1 => 9_500,
            _ => 9_000,
        }
    }

    fn standing(&self, now: u64) -> &'static str {
        if now < self.suspended_until {
            return "Suspended";
        }
        match self.band() {
            11_000 => "Excellent standing",
            10_500 => "Strong standing",
            10_000 => "Standard standing",
            9_500 => "Reduced standing",
            _ => "Low standing",
        }
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Purpose {
    Enrollment,
    Periodic,
    Suspension,
    Accommodation,
}

impl Purpose {
    fn panel(self) -> bool {
        self == Self::Accommodation
    }
}

#[derive(Deserialize, Serialize)]
struct Case {
    id: Id,
    subject: Id,
    purpose: Purpose,
    created: u64,
    suspension_index: u32,
    target: usize,
    assignments: Vec<Assignment>,
    capture: Option<Capture>,
    outcome: Option<Answer>,
    split: bool,
    suspect: Option<Id>,
}

#[derive(Deserialize, Serialize)]
struct Assignment {
    id: Id,
    verifier: Id,
    issued: u64,
    cancelled: bool,
    answer: Option<Answer>,
    proof: Option<Id>,
}

#[derive(Clone, Copy)]
pub(super) enum Effect {
    Confirm { human: Id, key: Id },
    Merge { duplicate: Id, survivor: Id },
    Rotate { human: Id, key: Id },
}

#[derive(Deserialize, Serialize)]
pub struct PrivateState {
    clock: ClockMode,
    now: u64,
    #[serde(default = "default_period_seconds")]
    period_seconds: u64,
    people: Vec<Person>,
    cases: Vec<Case>,
}

impl PrivateState {
    pub(super) fn bootstrap(
        chain: &ChainV2,
        mode: ClockMode,
        now: u64,
        captures: Vec<BootstrapCapture>,
        periodic_days: u16,
    ) -> RegistryResult<Self> {
        let seeds = chain.manifest().bootstrap().seeds();
        check_bootstrap(&captures, seeds.len())?;
        if !(1..=3_650).contains(&periodic_days) {
            return Err("periodic review interval must be 1 to 3650 days".into());
        }
        let mut state = Self {
            clock: mode,
            now,
            period_seconds: u64::from(periodic_days) * DAY,
            people: Vec::new(),
            cases: Vec::new(),
        };
        for (position, seed) in seeds.iter().enumerate() {
            let input = captures
                .iter()
                .find(|input| input.seed_index as usize == position)
                .ok_or("missing bootstrap capture")?;
            let id = *seed.id().as_bytes();
            let mut person =
                Person::new(id, *seed.public_key().as_bytes(), city(&input.city)?, None);
            person.status = Status::Confirmed;
            person.capture = Some(input.capture.clone());
            person.enrollment_note = "bootstrap_confirmation".into();
            person.last_verified = now;
            state.people.push(person);
        }
        Ok(state)
    }

    pub(super) fn advance(&mut self, time: &str) -> RegistryResult<()> {
        let now = self.read_time(time)?;
        self.now = now;
        Ok(())
    }

    fn read_time(&self, time: &str) -> RegistryResult<u64> {
        let now = match (self.clock, time) {
            (_, "now") => super::super::unix_time()?.max(self.now),
            (ClockMode::Controlled, value) => value.parse()?,
            (ClockMode::Realtime, _) => {
                return Err("explicit time requires a controlled registry".into());
            }
        };
        if now < self.now {
            return Err("registry time cannot move backwards on the same branch".into());
        }
        Ok(now)
    }

    pub fn miner(&self, key: Id, time: &str) -> RegistryResult<(Id, u16)> {
        self.miner_at(key, self.read_time(time)?)
    }

    pub(super) fn miner_at_snapshot(&self, key: Id) -> RegistryResult<(Id, u16)> {
        self.miner_at(key, self.now)
    }

    fn miner_at(&self, key: Id, now: u64) -> RegistryResult<(Id, u16)> {
        let person = self.person_by_key(key)?;
        if !person.eligible(now) {
            return Err("mining requires an eligible verified human".into());
        }
        Ok((person.id, person.band()))
    }

    pub fn inbox(&self, key: Id) -> RegistryResult<serde_json::Value> {
        let person = self.person_by_key(key)?;
        let mut assignments = Vec::new();
        let mut cases = Vec::new();
        for case in &self.cases {
            let complete_count = case
                .assignments
                .iter()
                .filter(|item| item.answer.is_some())
                .count();
            for assignment in &case.assignments {
                if assignment.verifier != person.id {
                    continue;
                }
                let pending =
                    assignment.answer.is_none() && !assignment.cancelled && case.outcome.is_none();
                // This projection shares the frozen observation with its assigned
                // reviewer. Earlier answers and other reviewer identities stay hidden.
                assignments.push(serde_json::json!({
                    "assignment": assignment.id,
                    "case": case.id,
                    "subject": case.subject,
                    "purpose": case.purpose,
                    "active": pending,
                    "issued_at": assignment.issued,
                    "your_answer": assignment.answer,
                    "matching_candidate": case.suspect,
                    "can_attach_capture": pending && (case.target == 1
                        || (case.purpose == Purpose::Accommodation && case.capture.is_none()
                            && case.assignments.iter().find(|candidate| !candidate.cancelled)
                                .is_some_and(|candidate| candidate.id == assignment.id))),
                    "claim": "At the recorded observation, the applicant was physically verified and represented a distinct human under the experimental profile.",
                    "observed_at": case.created,
                    "instructions": if case.capture.is_none() && !case.purpose.panel() {
                        "Meet the subject in person, supervise the capture, and sign the result for this assignment."
                    } else {
                        "Review the same observation with the operator. If its circumstances cannot be assessed, report inconclusive."
                    }
                }));
            }
            if case.subject == person.id {
                let open = case
                    .assignments
                    .iter()
                    .filter(|item| item.answer.is_none() && !item.cancelled)
                    .count();
                cases.push(serde_json::json!({
                    "case": case.id,
                    "purpose": case.purpose,
                    "outcome": case.outcome,
                    "submitted": complete_count,
                    "outstanding": open,
                    "unresolved": case.split,
                    "reason": if case.outcome.is_some() { "resolved" }
                        else if case.target > complete_count + open { "insufficient_independent_local_reviewers" }
                        else if case.split { "unresolved_requires_more_evidence" }
                        else { "awaiting_assigned_verifiers" },
                }));
            }
        }
        Ok(serde_json::json!({
            "human": person.id,
            "city": person.city,
            "status": match person.status { Status::Pending => "pending", Status::Confirmed => "confirmed", Status::Duplicate(_) => "duplicate" },
            "enrollment_note": person.enrollment_note,
            "standing": person.standing(self.now),
            "points": person.points,
            "suspensions": person.suspensions,
            "suspended_until": person.suspended_until,
            "observed_at": self.now,
            "next_periodic_at": (person.status == Status::Confirmed).then(|| person.last_verified.saturating_add(self.period_seconds)),
            "mining_eligible": person.eligible(self.now),
            "reward_basis_points": person.eligible(self.now).then(|| person.band()),
            "suspension_review_pending": person.suspension_review,
            "assignments": assignments,
            "cases": cases,
        }))
    }

    pub(super) fn overview(&self) -> serde_json::Value {
        let pending: Vec<_> = self.cases.iter().filter(|case| case.outcome.is_none())
            .map(|case| {
                let assigned = case.assignments.iter().filter(|item| !item.cancelled).count();
                serde_json::json!({
                    "case": mirror_crypto::Hash256::from_bytes(case.id).to_hex(),
                    "purpose": case.purpose,
                    "insufficient": assigned < case.target,
                    "unresolved": case.split,
                    "outstanding": case.assignments.iter().filter(|item| !item.cancelled && item.answer.is_none()).count(),
                })
            }).collect();
        serde_json::json!({"pending": pending})
    }

    pub(super) fn apply(
        &mut self,
        signer: Id,
        request: &Request,
        proof: Id,
        key_acceptances: &BTreeSet<(Id, Id)>,
    ) -> RegistryResult<Option<Effect>> {
        match request {
            Request::Apply {
                city: region,
                accommodation,
            } => {
                if self.people.len() >= MAX_PEOPLE || self.key_seen(signer) {
                    return Err("key already reserved or private registry is at capacity".into());
                }
                self.people.push(Person::new(
                    random_id()?,
                    signer,
                    city(region)?,
                    *accommodation,
                ));
            }
            Request::MoveCity { city: region } => {
                let region = city(region)?;
                let person = self.person_by_key_mut(signer)?;
                let human = person.id;
                person.city = region;
                for case in &mut self.cases {
                    for item in &mut case.assignments {
                        if item.answer.is_none()
                            && (case.subject == human || item.verifier == human)
                        {
                            item.cancelled = true;
                        }
                    }
                }
            }
            Request::Review {
                assignment,
                answer,
                capture,
            } => return self.review(signer, *assignment, *answer, capture.as_ref(), proof),
            Request::Recheck => {
                let person = self.person_by_key(signer)?;
                if matches!(person.status, Status::Duplicate(_)) {
                    return Err(
                        "merged identities require operator review of the existing record".into(),
                    );
                }
                let purpose = if person.status == Status::Pending {
                    if person.accommodation.is_some() {
                        Purpose::Accommodation
                    } else {
                        Purpose::Enrollment
                    }
                } else {
                    Purpose::Periodic
                };
                self.open_case(person.id, purpose)?;
            }
            Request::RotateKey { new_key } => {
                let id = self.person_by_key(signer)?.id;
                if self.key_seen(*new_key) || !key_acceptances.contains(&(id, *new_key)) {
                    return Err("rotation requires an unused key and its signed acceptance".into());
                }
                let person = self.person_by_key_mut(signer)?;
                if person.status != Status::Confirmed {
                    return Err("rotation requires a confirmed identity".into());
                }
                person.prior_keys.push(person.key);
                person.key = *new_key;
                return Ok(Some(Effect::Rotate {
                    human: id,
                    key: *new_key,
                }));
            }
            Request::AcceptKey { .. } => {}
            Request::Inbox | Request::Mine => {
                return Err("request does not mutate the registry".into());
            }
        }
        Ok(None)
    }

    pub(super) fn schedule(&mut self) -> RegistryResult<()> {
        let mut due = Vec::new();
        for person in &self.people {
            let purpose = match person.status {
                Status::Pending if person.capture.is_none() && person.accommodation.is_some() => {
                    Some(Purpose::Accommodation)
                }
                Status::Pending if person.capture.is_none() => Some(Purpose::Enrollment),
                Status::Confirmed if person.suspension_review => Some(Purpose::Suspension),
                Status::Confirmed
                    if self.now.saturating_sub(person.last_verified) >= self.period_seconds =>
                {
                    Some(Purpose::Periodic)
                }
                _ => None,
            };
            if let Some(purpose) = purpose {
                // An application receives one initial case. Explicit Recheck can
                // reopen a concluded case with a fresh supervised observation.
                if !self.cases.iter().any(|case| {
                    case.subject == person.id
                        && case.purpose == purpose
                        && match purpose {
                            Purpose::Suspension => case.suspension_index == person.suspensions,
                            Purpose::Periodic => {
                                case.outcome.is_none()
                                    || case.created
                                        >= person.last_verified.saturating_add(self.period_seconds)
                            }
                            _ => true,
                        }
                }) {
                    due.push((person.id, purpose));
                }
            }
        }
        for (id, purpose) in due {
            self.open_case(id, purpose)?;
        }

        for index in 0..self.cases.len() {
            if self.cases[index].outcome.is_some() {
                continue;
            }
            let subject = self.cases[index].subject;
            let eligible: Vec<Id> = self
                .people
                .iter()
                .filter(|person| person.eligible(self.now))
                .map(|person| person.id)
                .collect();
            for item in &mut self.cases[index].assignments {
                if item.answer.is_none()
                    && (!eligible.contains(&item.verifier)
                        || self.now.saturating_sub(item.issued) >= ASSIGNMENT_LIFETIME)
                {
                    item.cancelled = true;
                }
            }
            while self.cases[index]
                .assignments
                .iter()
                .filter(|item| !item.cancelled)
                .count()
                < self.cases[index].target
                && self.cases[index].assignments.len() < MAX_CASE_ASSIGNMENTS
            {
                let region = &self.person(subject)?.city;
                let case = &self.cases[index];
                let candidates: Vec<_> = self
                    .people
                    .iter()
                    .filter(|person| {
                        person.id != subject
                            && person.eligible(self.now)
                            && &person.city == region
                            && !self.has_pending_reciprocal(subject, person.id)
                            && !case
                                .assignments
                                .iter()
                                .any(|item| item.verifier == person.id)
                    })
                    .map(|person| person.id)
                    .collect();
                if candidates.is_empty() {
                    break;
                }
                let novel = candidates
                    .iter()
                    .copied()
                    .filter(|id| !self.recent_pair(subject, *id))
                    .collect::<Vec<_>>();
                let choices = if novel.is_empty() {
                    &candidates
                } else {
                    &novel
                };
                let verifier = choices[random_below(choices.len())?];
                self.cases[index].assignments.push(Assignment {
                    id: random_id()?,
                    verifier,
                    issued: self.now,
                    cancelled: false,
                    answer: None,
                    proof: None,
                });
            }
        }
        Ok(())
    }

    fn has_pending_reciprocal(&self, subject: Id, verifier: Id) -> bool {
        self.cases.iter().any(|case| {
            case.subject == verifier
                && case.outcome.is_none()
                && case.assignments.iter().any(|item| {
                    item.verifier == subject && item.answer.is_none() && !item.cancelled
                })
        })
    }

    fn recent_pair(&self, first: Id, second: Id) -> bool {
        self.cases.iter().rev().take(16).any(|case| {
            case.assignments.iter().any(|item| {
                !item.cancelled
                    && ((case.subject == first && item.verifier == second)
                        || (case.subject == second && item.verifier == first))
            })
        })
    }

    fn open_case(&mut self, subject: Id, purpose: Purpose) -> RegistryResult<()> {
        let suspension_index = self.person(subject)?.suspensions;
        if self.cases.iter().any(|case| {
            case.subject == subject
                && case.purpose == purpose
                && case.outcome.is_none()
                && (purpose != Purpose::Suspension || case.suspension_index == suspension_index)
        }) {
            return Ok(());
        }
        if self.cases.len() >= MAX_CASES {
            return Err("private case history is at capacity".into());
        }
        self.cases.push(Case {
            id: random_id()?,
            subject,
            purpose,
            created: self.now,
            suspension_index,
            target: if purpose.panel() { 3 } else { 1 },
            assignments: Vec::new(),
            capture: None,
            outcome: None,
            split: false,
            suspect: None,
        });
        Ok(())
    }

    fn review(
        &mut self,
        signer: Id,
        assignment_id: Id,
        answer: Answer,
        capture: Option<&Capture>,
        proof: Id,
    ) -> RegistryResult<Option<Effect>> {
        let verifier = self.person_by_key(signer)?;
        if !verifier.eligible(self.now) {
            return Err("verifier is not eligible at the selected time".into());
        }
        let verifier = verifier.id;
        let (case_index, assignment_index) = self
            .cases
            .iter()
            .enumerate()
            .find_map(|(index, case)| {
                case.assignments
                    .iter()
                    .position(|item| item.id == assignment_id)
                    .map(|slot| (index, slot))
            })
            .ok_or("unknown assigned review")?;
        let case = &self.cases[case_index];
        let item = &case.assignments[assignment_index];
        if case.outcome.is_some()
            || item.verifier != verifier
            || item.cancelled
            || item.answer.is_some()
            || self.now.saturating_sub(item.issued) >= ASSIGNMENT_LIFETIME
        {
            return Err("assignment is unavailable to this reviewer".into());
        }
        let first = case.target == 1;
        let first_panel = case.purpose == Purpose::Accommodation
            && case.capture.is_none()
            && case.assignments.iter().position(|item| !item.cancelled) == Some(assignment_index);
        if (!first && !first_panel && capture.is_some())
            || (first && answer == Answer::Supports && capture.is_none())
        {
            return Err(
                "capture must be supplied only for the first supervised observation".into(),
            );
        }
        let subject = case.subject;
        let case = &mut self.cases[case_index];
        case.assignments[assignment_index].answer = Some(answer);
        case.assignments[assignment_index].proof = Some(proof);
        if first {
            return self.record_primary(case_index, answer, capture);
        }
        if first_panel {
            if let Some(capture) = capture {
                let possible = self
                    .people
                    .iter()
                    .filter(|person| person.id != subject)
                    .filter_map(|person| person.capture.as_ref())
                    .any(|previous| capture.has_close_modality(previous));
                self.cases[case_index].capture = Some(capture.clone());
                let person = self.person_mut(subject)?;
                person.capture = Some(capture.clone());
                if possible {
                    person.enrollment_note = "accommodation_possible_duplicate".into();
                }
            }
        }
        self.resolve(case_index)
    }

    fn record_primary(
        &mut self,
        index: usize,
        answer: Answer,
        capture: Option<&Capture>,
    ) -> RegistryResult<Option<Effect>> {
        let case = &self.cases[index];
        let subject = case.subject;
        let assessment = capture.map_or(Match::Inconclusive, |capture| {
            self.match_capture(subject, capture)
        });
        let purpose = case.purpose;
        let case = &mut self.cases[index];
        case.capture = capture.cloned();
        case.created = self.now;
        case.target = 2;
        if let Match::Suspected(survivor) = assessment {
            case.suspect = Some(survivor);
        }
        if answer != Answer::Supports || !matches!(assessment, Match::Clear) {
            let person = self.person_mut(subject)?;
            person.enrollment_note = if matches!(assessment, Match::Suspected(_)) {
                "suspected_duplicate"
            } else {
                "review_pending"
            }
            .into();
            // Keep the comparable evidence searchable while the case is pending.
            if person.status == Status::Pending {
                person.capture = capture.filter(|entry| entry.complete()).cloned();
            }
            return Ok(None);
        }
        let person = self.person_mut(subject)?;
        if purpose == Purpose::Enrollment && person.status == Status::Pending {
            person.capture = capture.cloned();
            person.enrollment_note = "awaiting_independent_support".into();
        }
        Ok(None)
    }

    fn resolve(&mut self, case_index: usize) -> RegistryResult<Option<Effect>> {
        let case = &self.cases[case_index];
        let answers: Vec<_> = case
            .assignments
            .iter()
            .filter_map(|item| item.answer.map(|answer| (item.verifier, answer)))
            .collect();
        if answers.len() < case.target {
            return Ok(None);
        }
        let purpose = case.purpose;
        let subject = case.subject;
        let suspension_index = case.suspension_index;
        let suspect = case.suspect;
        let target = case.target;
        let outcome = if target == 2 {
            if answers[0].1 == answers[1].1
                && answers[0].1 != Answer::Inconclusive
                && suspect.is_none()
            {
                Some(answers[0].1)
            } else {
                self.cases[case_index].target += 3;
                return Ok(None);
            }
        } else {
            let third = &answers[target - 3..target];
            if third[0].1 == third[1].1
                && third[1].1 == third[2].1
                && third[0].1 != Answer::Inconclusive
            {
                Some(third[0].1)
            } else {
                let case = &mut self.cases[case_index];
                case.split = true;
                case.target += 3;
                return Ok(None);
            }
        };
        let outcome = outcome.expect("unanimous result");
        self.cases[case_index].outcome = Some(outcome);
        if !purpose.panel() {
            for (verifier, answer) in answers.iter().take(2) {
                if *answer != Answer::Inconclusive {
                    self.score(*verifier, *answer == outcome)?;
                }
            }
        }
        if outcome == Answer::Supports {
            let captured = self.cases[case_index].capture.clone();
            if let Some(capture) = captured
                .filter(|capture| matches!(self.match_capture(subject, capture), Match::Clear))
            {
                let now = self.now;
                let person = self.person_mut(subject)?;
                person.capture = Some(capture);
                person.last_verified = now;
                if purpose == Purpose::Suspension && person.suspensions == suspension_index {
                    person.suspension_review = false;
                }
                if purpose == Purpose::Enrollment
                    && person.status == Status::Pending
                    && person.accommodation.is_none()
                {
                    person.status = Status::Confirmed;
                    person.enrollment_note = "confirmed".into();
                    return Ok(Some(Effect::Confirm {
                        human: subject,
                        key: person.key,
                    }));
                }
            }
        }
        if purpose == Purpose::Accommodation {
            let person = self.person_mut(subject)?;
            if person.enrollment_note != "accommodation_possible_duplicate" {
                person.enrollment_note = "accommodation_reviewed_capture_still_required".into();
            }
        }
        if outcome == Answer::Contradicts {
            if let Some(survivor) = suspect {
                if self.person(survivor)?.status == Status::Confirmed {
                    let person = self.person_mut(subject)?;
                    let confirmed = person.status == Status::Confirmed;
                    person.status = Status::Duplicate(survivor);
                    person.enrollment_note = "duplicate_merge".into();
                    if confirmed {
                        return Ok(Some(Effect::Merge {
                            duplicate: subject,
                            survivor,
                        }));
                    }
                }
            }
        }
        Ok(None)
    }

    fn score(&mut self, human: Id, correct: bool) -> RegistryResult<()> {
        let now = self.now;
        let person = self.person_mut(human)?;
        if correct {
            person.points = person.points.saturating_add(1);
        } else {
            person.points = person.points.saturating_sub(1);
            if now >= person.suspended_until && (person.suspensions > 0 || person.points <= -3) {
                person.suspensions = person
                    .suspensions
                    .checked_add(1)
                    .ok_or("suspension counter exhausted")?;
                let duration = u64::from(person.suspensions)
                    .checked_mul(3 * MONTH)
                    .ok_or("suspension time overflow")?;
                person.suspended_until = now
                    .checked_add(duration)
                    .ok_or("suspension time overflow")?;
                person.suspension_review = true;
            }
        }
        Ok(())
    }

    fn match_capture(&self, person: Id, capture: &Capture) -> Match {
        if !capture.complete() {
            return Match::Inconclusive;
        }
        let mut match_id = None;
        let mut inconclusive = false;
        let mut multiple_matches = false;
        for other in &self.people {
            if other.id == person || matches!(other.status, Status::Duplicate(_)) {
                continue;
            }
            let Some(previous) = &other.capture else {
                continue;
            };
            if !previous.complete() {
                // Pending accommodation evidence can flag a possible match but
                // cannot resolve an identity with the missing modality.
                inconclusive |= capture.has_close_modality(previous);
                continue;
            }
            match capture.compare(previous) {
                Comparison::Match if match_id.is_none() => match_id = Some(other.id),
                Comparison::Match => multiple_matches = true,
                Comparison::Inconclusive => inconclusive = true,
                Comparison::Distinct => {}
            }
        }
        match (multiple_matches, inconclusive, match_id) {
            (true, _, _) => Match::Inconclusive,
            (false, _, Some(id)) => Match::Suspected(id),
            (false, true, None) => Match::Inconclusive,
            (false, false, None) => Match::Clear,
        }
    }

    fn key_seen(&self, key: Id) -> bool {
        self.people
            .iter()
            .any(|person| person.key == key || person.prior_keys.contains(&key))
    }

    fn person(&self, id: Id) -> RegistryResult<&Person> {
        self.people
            .iter()
            .find(|person| person.id == id)
            .ok_or("unknown private identity".into())
    }

    fn person_mut(&mut self, id: Id) -> RegistryResult<&mut Person> {
        self.people
            .iter_mut()
            .find(|person| person.id == id)
            .ok_or("unknown private identity".into())
    }

    fn person_by_key(&self, key: Id) -> RegistryResult<&Person> {
        self.people
            .iter()
            .find(|person| person.key == key)
            .ok_or("unknown private credential".into())
    }

    fn person_by_key_mut(&mut self, key: Id) -> RegistryResult<&mut Person> {
        self.people
            .iter_mut()
            .find(|person| person.key == key)
            .ok_or("unknown private credential".into())
    }
}

enum Match {
    Clear,
    Suspected(Id),
    Inconclusive,
}

fn city(value: &str) -> RegistryResult<String> {
    if value.is_empty()
        || value.len() > 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err("city must be a private normalized lowercase city code".into());
    }
    Ok(value.to_owned())
}

fn random_below(upper: usize) -> RegistryResult<usize> {
    let upper = u64::try_from(upper)?;
    let complete = u64::MAX - u64::MAX % upper;
    loop {
        let mut sample = [0; 8];
        getrandom::fill(&mut sample).map_err(|_| "verifier assignment randomness unavailable")?;
        let value = u64::from_le_bytes(sample);
        if value < complete {
            return Ok((value % upper) as usize);
        }
    }
}

#[cfg(test)]
mod tests;
