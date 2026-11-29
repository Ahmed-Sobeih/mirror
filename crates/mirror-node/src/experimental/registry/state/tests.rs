use super::*;

fn person(number: u8) -> Id {
    [number; 32]
}

fn state() -> PrivateState {
    let mut people = Vec::new();
    for number in 1..=10 {
        let mut human = Person::new(person(number), person(number), "local".into(), None);
        human.status = Status::Confirmed;
        human.last_verified = 1;
        people.push(human);
    }
    PrivateState {
        clock: ClockMode::Controlled,
        now: 1,
        period_seconds: default_period_seconds(),
        people,
        cases: Vec::new(),
    }
}

fn verify_round(state: &mut PrivateState, prior: [Answer; 2], followups: [Answer; 3]) {
    let nonce = state.cases.len() as u64;
    let id_for = |index: u8| {
        let mut id = [0; 32];
        id[..8].copy_from_slice(&nonce.to_le_bytes());
        id[8] = index;
        id
    };
    let id = id_for(0);
    state.cases.push(Case {
        id,
        subject: person(10),
        purpose: Purpose::Periodic,
        created: state.now,
        suspension_index: 0,
        target: 2,
        assignments: [1, 2]
            .into_iter()
            .zip(prior)
            .map(|(verifier, answer)| Assignment {
                id: id_for(verifier),
                verifier: person(verifier),
                issued: state.now,
                cancelled: false,
                answer: Some(answer),
                proof: Some(person(verifier)),
            })
            .collect(),
        capture: None,
        outcome: None,
        split: false,
        suspect: None,
    });
    let case_index = state.cases.len() - 1;
    state.resolve(case_index).unwrap();
    assert_eq!(state.cases[case_index].target, 5);
    let score_before = state.person(person(1)).unwrap().points;
    for (index, answer) in followups.into_iter().enumerate() {
        let verifier = (index + 3) as u8;
        let assignment = id_for(verifier);
        state.cases[case_index].assignments.push(Assignment {
            id: assignment,
            verifier: person(verifier),
            issued: state.now,
            cancelled: false,
            answer: None,
            proof: None,
        });
        state
            .review(person(verifier), assignment, answer, None, person(verifier))
            .unwrap();
        if index != 2 {
            assert_eq!(state.person(person(1)).unwrap().points, score_before);
        }
        assert!(
            state
                .review(person(verifier), assignment, answer, None, person(verifier))
                .is_err()
        );
    }
}

#[test]
fn only_adjudicated_errors_escalate_and_every_suspension_schedules_a_review() {
    let yes = Answer::Supports;
    let no = Answer::Contradicts;
    let mut state = state();

    verify_round(&mut state, [yes, no], [yes, no, Answer::Inconclusive]);
    assert_eq!(state.person(person(1)).unwrap().points, 0);
    assert!(state.cases.last().unwrap().outcome.is_none());

    for points in [-1, -2, -3] {
        verify_round(&mut state, [yes, no], [no; 3]);
        assert_eq!(state.person(person(1)).unwrap().points, points);
    }
    for number in 1..=3 {
        let wrong = state.person(person(1)).unwrap();
        assert!(wrong.status == Status::Confirmed);
        assert_eq!(wrong.suspensions, number);
        assert_eq!(
            wrong.suspended_until - state.now,
            u64::from(number) * 3 * MONTH
        );
        assert!(!wrong.eligible(state.now));
        assert_eq!(wrong.standing(state.now), "Suspended");
        let expires = wrong.suspended_until;
        state.schedule().unwrap();
        let review = state
            .cases
            .iter()
            .find(|case| {
                case.purpose == Purpose::Suspension
                    && case.subject == person(1)
                    && case.suspension_index == number
            })
            .unwrap();
        assert!(
            review
                .assignments
                .iter()
                .all(|assignment| assignment.verifier != person(1))
        );
        state.now = expires;
        assert!(state.person(person(1)).unwrap().eligible(state.now));
        state.score(person(1), true).unwrap();
        if number < 3 {
            verify_round(&mut state, [yes, no], [no; 3]);
        }
    }
    assert_eq!(state.person(person(1)).unwrap().points, -2);
    assert_eq!(
        state.person(person(1)).unwrap().standing(state.now),
        "Low standing"
    );
    state.score(person(1), true).unwrap();
    assert_eq!(
        state.person(person(1)).unwrap().standing(state.now),
        "Reduced standing"
    );
}

#[test]
fn capture_uncertainty_and_global_matching_ignore_city() {
    let mut state = state();
    state.person_mut(person(2)).unwrap().city = "second-city".into();
    let candidate = serde_json::json!({
        "version": 1, "source": "synthetic",
        "fingerprint": { "finger": "left_little", "quality": 90, "features": [25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40]},
        "ecg": {"quality": 95, "beats": 25, "rr_ms": 700, "pr_ms": 115, "qrs_ms": 72, "qtc_ms": 400, "p_uv": 120, "r_uv": 1100},
    });
    let mut fresh = candidate.clone();
    fresh["ecg"]["rr_ms"] = 712.into();
    fresh["fingerprint"]["features"][0] = 27.into();
    state.person_mut(person(2)).unwrap().capture = Some(serde_json::from_value(candidate).unwrap());
    let capture = serde_json::from_value(fresh.clone()).unwrap();
    assert!(
        matches!(state.match_capture(person(1), &capture), Match::Suspected(id) if id == person(2))
    );
    fresh["ecg"] = serde_json::Value::Null;
    let missing = serde_json::from_value(fresh).unwrap();
    assert!(matches!(
        state.match_capture(person(1), &missing),
        Match::Inconclusive
    ));
}

#[test]
fn configured_period_schedules_one_direction_of_a_pending_pair() {
    let mut state = state();
    state.period_seconds = DAY;
    state.people.truncate(2);
    state.now = DAY;
    state.schedule().unwrap();
    assert!(state.cases.is_empty());
    state.now += 1;
    state.schedule().unwrap();
    assert_eq!(state.cases.len(), 2);
    assert_eq!(state.cases[0].assignments[0].verifier, person(2));
    assert!(state.cases[1].assignments.is_empty());
}
