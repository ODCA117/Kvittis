use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    routing::post as route_post,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use uuid::Uuid;

use crate::{
    api::{authorized_user_handler, expense_handler, group_handler, unauthorized_user_handler},
    db::db_sqlite::SqliteStore,
    state::AppState,
};

async fn app() -> Router {
    let store = SqliteStore::connect(":memory:").await.unwrap();
    Router::new()
        .route("/api/unauth_user", route_post(unauthorized_user_handler))
        .route("/api/auth_user", route_post(authorized_user_handler))
        .route("/api/group", route_post(group_handler))
        .route("/api/expense", route_post(expense_handler))
        .with_state(AppState::new(store))
}

async fn post(app: &Router, path: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
    let mut request = Request::post(path).header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap())
}

async fn register(app: &Router) -> (Value, String) {
    let username = Uuid::new_v4().to_string();
    let password = "expense_validation_password";
    let (status, _) = post(
        app,
        "/api/unauth_user",
        None,
        json!({
            "action": "register",
            "user": {"username": username, "email": format!("{username}@example.invalid"), "password": password}
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, login) = post(
        app,
        "/api/unauth_user",
        None,
        json!({"action": "login", "username": username, "password": password}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    (
        login["user"]["id"].clone(),
        login["token"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn rejects_invalid_amounts_and_empty_participants_without_creating_expenses() {
    let app = app().await;
    let (payer, token) = register(&app).await;

    for amount in [0, -1, i64::MIN] {
        let (status, _) = post(
            &app,
            "/api/expense",
            Some(&token),
            json!({
                "action": "create", "payer": payer, "participants": [payer],
                "amount": amount, "group_id": null
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "amount: {amount}");
        let (status, expenses) = post(
            &app,
            "/api/expense",
            Some(&token),
            json!({
                "action": "list_for_user", "user_id": payer
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(expenses, json!([]));
    }

    let (status, expense) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "create", "payer": payer, "participants": [payer],
            "amount": 1, "group_id": null
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, fetched) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "get", "id": expense["id"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fetched["amount"], 1);
    let (status, group) = post(
        &app,
        "/api/group",
        Some(&token),
        json!({"action": "create", "name": "Non-empty expenses"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    for group_id in [Value::Null, group["id"].clone()] {
        let (status, _) = post(
            &app,
            "/api/expense",
            Some(&token),
            json!({
                "action": "create", "payer": payer, "participants": [],
                "amount": 100, "group_id": group_id
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    let (status, expenses) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({"action": "list_for_user", "user_id": payer}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expenses.as_array().unwrap().len(), 1);
    let (status, expenses) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({"action": "list_for_group", "group_id": group["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expenses, json!([]));
}

#[tokio::test]
async fn rejects_duplicate_participants_without_creating_expenses() {
    let app = app().await;
    let (payer, token) = register(&app).await;
    let (other, _) = register(&app).await;
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "create", "payer": payer, "participants": [other, payer, other],
            "amount": 100, "group_id": null
        }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, expenses) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "list_for_user", "user_id": payer
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expenses, json!([]));

    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "create", "payer": payer, "participants": [other, payer],
            "amount": 100, "group_id": null
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "create", "payer": other, "participants": [payer],
            "amount": 100, "group_id": null
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn rejects_missing_or_deleted_users_without_creating_expenses() {
    let app = app().await;
    let (caller, token) = register(&app).await;
    let (deleted, deleted_token) = register(&app).await;
    let (status, _) = post(
        &app,
        "/api/auth_user",
        Some(&deleted_token),
        json!({
            "action": "delete"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for unknown in [json!(Uuid::nil()), deleted] {
        for (payer, participants) in [
            (unknown.clone(), json!([caller])),
            (caller.clone(), json!([caller, unknown])),
        ] {
            let (status, _) = post(
                &app,
                "/api/expense",
                Some(&token),
                json!({
                    "action": "create", "payer": payer, "participants": participants,
                    "amount": 100, "group_id": null
                }),
            )
            .await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            let (status, expenses) = post(
                &app,
                "/api/expense",
                Some(&token),
                json!({
                    "action": "list_for_user", "user_id": caller
                }),
            )
            .await;
            assert_eq!(status, StatusCode::OK);
            assert_eq!(expenses, json!([]));
        }
    }
}

#[tokio::test]
async fn group_expenses_require_member_payers_and_participants() {
    let app = app().await;
    let (owner, token) = register(&app).await;
    let (member, member_token) = register(&app).await;
    let (outsider, outsider_token) = register(&app).await;
    let (status, group) = post(
        &app,
        "/api/group",
        Some(&token),
        json!({
            "action": "create", "name": "Validation"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let group_id = &group["id"];
    let (status, _) = post(
        &app,
        "/api/group",
        Some(&token),
        json!({
            "action": "add_member", "group_id": group_id, "new_member": member, "role": "Member"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    for (payer, participants) in [
        (outsider.clone(), json!([member])),
        (owner.clone(), json!([member, outsider])),
    ] {
        let (status, _) = post(
            &app,
            "/api/expense",
            Some(&token),
            json!({
                "action": "create", "payer": payer, "participants": participants,
                "amount": 100, "group_id": group_id
            }),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        let (status, expenses) = post(
            &app,
            "/api/expense",
            Some(&token),
            json!({
                "action": "list_for_group", "group_id": group_id
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(expenses, json!([]));
    }

    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&outsider_token),
        json!({
            "action": "create", "payer": owner, "participants": [member],
            "amount": 100, "group_id": group_id
        }),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, expense) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "create", "payer": member, "participants": [member],
            "amount": 100, "group_id": group_id
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(expense["payer"], member);
    let (status, expenses) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({
            "action": "list_for_group", "group_id": group_id
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expenses.as_array().unwrap().len(), 1);
    let (status, _) = post(
        &app,
        "/api/group",
        Some(&token),
        json!({"action": "delete", "group_id": group_id}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&member_token),
        json!({"action": "get", "id": expense["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&token),
        json!({"action": "get", "id": expense["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn expense_deletion_uses_participants_or_current_group_members() {
    let app = app().await;
    let (payer, payer_token) = register(&app).await;
    let (participant, participant_token) = register(&app).await;
    let (group_member, group_member_token) = register(&app).await;
    let (_, outsider_token) = register(&app).await;

    let (status, group) = post(
        &app,
        "/api/group",
        Some(&payer_token),
        json!({"action": "create", "name": "Deletion"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    for member in [&participant, &group_member] {
        let (status, _) = post(
            &app,
            "/api/group",
            Some(&payer_token),
            json!({
                "action": "add_member", "group_id": group["id"],
                "new_member": member, "role": "Member"
            }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    let (status, non_group_expense) = post(
        &app,
        "/api/expense",
        Some(&payer_token),
        json!({
            "action": "create", "payer": payer, "participants": [participant],
            "amount": 100, "group_id": null
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);

    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&outsider_token),
        json!({"action": "delete", "id": non_group_expense["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&participant_token),
        json!({"action": "get", "id": non_group_expense["id"]}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "denied deletion must preserve expense"
    );

    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&payer_token),
        json!({"action": "delete", "id": non_group_expense["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "payer is not a participant");
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&participant_token),
        json!({"action": "delete", "id": non_group_expense["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, group_expense) = post(
        &app,
        "/api/expense",
        Some(&payer_token),
        json!({
            "action": "create", "payer": payer, "participants": [participant],
            "amount": 200, "group_id": group["id"]
        }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&outsider_token),
        json!({"action": "delete", "id": group_expense["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&payer_token),
        json!({"action": "get", "id": group_expense["id"]}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "denied deletion must preserve expense"
    );

    let (status, _) = post(
        &app,
        "/api/expense",
        Some(&group_member_token),
        json!({"action": "delete", "id": group_expense["id"]}),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "current member need not be a participant"
    );
}
