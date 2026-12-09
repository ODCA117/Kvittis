use std::str::FromStr;
use std::sync::Arc;
use std::sync::LazyLock;

use anyhow::{Result, anyhow};
use argon2::PasswordVerifier;
use argon2::password_hash::rand_core::OsRng;
use argon2::{Argon2, PasswordHash, PasswordHasher, password_hash::SaltString};
use axum::RequestPartsExt;
use axum_extra::TypedHeader;
use axum_extra::headers::Authorization;
use axum_extra::headers::authorization::Bearer;
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use common::FriendRequest;
use common::FriendRequestAction;
use common::FriendRequestId;
use common::FriendRequestState;
use common::GroupRole;
use common::PublicUser;
use common::api::FriendRequestResponse;
use jsonwebtoken::TokenData;
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation};
use tokio::sync::RwLock;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::account_session::AccountSession;
use crate::api::Claims;
use crate::db::FriendRequestRow;
use crate::db::{ExpenseRow, GroupRow, Store, UserRow};
use std::collections::{HashMap, HashSet};

use common::{
    Expense, Group, GroupId, NewUser, User, UserId,
    api::{
        BalanceEntry, CreateExpenseRequest, CreateGroupRequest, DeleteExpenseRequest,
        GetExpenseRequest, GroupBalance, ListGroupResponse, NewGroupMemberRequest, TokenType,
    },
};

#[cfg(not(test))]
static KEYS: LazyLock<Keys> = LazyLock::new(|| {
    let secret = std::env::var("JWT_SECRET").expect("JWT_SECRET must be set");
    Keys::new(secret.as_bytes())
});

#[cfg(test)]
static KEYS: LazyLock<Keys> = LazyLock::new(|| Keys::new(b"test-only-secret"));

struct Keys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl Keys {
    fn new(secret: &[u8]) -> Self {
        Self {
            encoding: EncodingKey::from_secret(secret),
            decoding: DecodingKey::from_secret(secret),
        }
    }
}

#[derive(Debug)]
pub enum AccessError {
    ExpenseNotFound,
    GroupNotFound,
    Forbidden,
    InvalidExpense(&'static str),
}

impl std::fmt::Display for AccessError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ExpenseNotFound => "Expense not found",
            Self::GroupNotFound => "Group not found",
            Self::Forbidden => "Not allowed",
            Self::InvalidExpense(message) => message,
        })
    }
}

impl std::error::Error for AccessError {}

struct AppStateData {
    store: Box<dyn Store>,
}

impl AppStateData {
    fn new(store: impl Store + 'static) -> Self {
        Self {
            store: Box::new(store),
        }
    }

    async fn can_access_expense(&self, user: UserId, expense: &ExpenseRow) -> Result<bool> {
        if expense.payer == user || expense.participants.contains(&user) {
            return Ok(true);
        }
        match expense.group_id {
            Some(group_id) => Ok(self
                .store
                .get_group_for_user(user, group_id)
                .await?
                .is_some()),
            None => Ok(false),
        }
    }

    async fn visible_expenses(&self, user: UserId, rows: Vec<ExpenseRow>) -> Result<Vec<Expense>> {
        let mut expenses = Vec::new();
        for row in rows {
            if self.can_access_expense(user, &row).await? {
                expenses.push(row.into());
            }
        }
        Ok(expenses)
    }
}

#[derive(Clone)]
pub struct AppState {
    data: Arc<RwLock<AppStateData>>,
}

impl AppState {
    pub fn new(store: impl Store + 'static) -> AppState {
        AppState {
            data: Arc::new(RwLock::new(AppStateData::new(store))),
        }
    }

    pub async fn validate_jwt(
        &self,
        parts: &mut axum::http::request::Parts,
    ) -> Result<TokenData<Claims>> {
        debug!("Validate user");
        let TypedHeader(Authorization(bearer)) = parts
            .extract::<TypedHeader<Authorization<Bearer>>>()
            .await
            .map_err(|_| anyhow!("Invalid Token"))?;
        let token_data =
            jsonwebtoken::decode::<Claims>(bearer.token(), &KEYS.decoding, &Validation::default())
                .map_err(|_| anyhow!("Invalid Token"))?;

        if !token_data.claims.app.eq("Kvittis") {
            anyhow::bail!("Invalid Token");
        }

        let guard = self.data.read().await;
        let acc_session: AccountSession = guard
            .store
            .get_account_session(token_data.claims.sid)
            .await?
            .into();
        if !acc_session.is_valid(token_data.claims.sub) {
            anyhow::bail!("Invalid Token");
        }

        if guard
            .store
            .get_user_by_id(token_data.claims.sub)
            .await?
            .is_none()
        {
            anyhow::bail!("Invalid Token");
        }

        Ok(token_data)
    }

    pub async fn register_user(&self, user: NewUser) -> Result<User> {
        let guard = self.data.write().await;
        let user = create_user_row_from_new_user(user);

        let stored = guard.store.create_user(user).await?;

        debug!("User added: {:?}", stored);
        Ok(stored.into())
    }

    pub async fn login_user(
        &self,
        username: String,
        password: String,
    ) -> Result<(User, String, TokenType)> {
        let guard = self.data.write().await;
        let user = guard
            .store
            .get_user_by_name(username)
            .await?
            .ok_or(anyhow!("Authentication failed"))?;

        let parsed_hash =
            PasswordHash::new(&user.password_hash).map_err(|_| anyhow!("Authentication failed"))?;
        // debug!("Password, hash:{:?}", parsed_hash);
        // let new_hash = Argon2::default()
        //     .hash_password(password.as_bytes(), parsed_hash.salt.unwrap())
        //     .map_err(|_| anyhow!("failed to authenticate"))?
        //     .to_string();
        // let new_parsed_hash =
        //     PasswordHash::new(&new_hash).map_err(|_| anyhow!("Authentication failed"))?;
        // debug!("new Passowrd hash: {:?}", new_parsed_hash);

        Argon2::default()
            .verify_password(password.as_bytes(), &parsed_hash)
            .map_err(|_| anyhow!("Authentication failed"))?;

        let created = Utc::now();
        let expires =
            created + TimeDelta::try_hours(24).expect("Should fit 24 hours in the TimeDelta");
        let acc_session = AccountSession::new(user.id, created, expires);
        let claims = Claims {
            sub: user.id,
            sid: acc_session.get_id(),
            app: "Kvittis".to_owned(),
            exp: expires.timestamp() as usize,
        };

        guard.store.add_account_session(acc_session.into()).await?;

        let token = jsonwebtoken::encode(&Header::default(), &claims, &KEYS.encoding)?;
        // debug!("token: {:?}", token);

        Ok((user.into(), token, TokenType::Bearer))
    }

    pub async fn logout_user(&self, claims: Claims) -> Result<()> {
        let guard = self.data.write().await;
        guard
            .store
            .revoke_account_session(claims.sid, Utc::now().timestamp_millis())
            .await?;
        Ok(())
    }

    pub async fn get_user(&self, id: UserId) -> Result<User> {
        let guard = self.data.read().await;
        let mut user: User = guard
            .store
            .get_user_by_id(id)
            .await?
            .ok_or_else(|| anyhow!("Failed to get user"))?
            .into();

        let friends = guard.store.get_user_friends(id).await?;
        debug!("friends: {:?}", friends);
        user.friends = friends;

        Ok(user)
    }

    pub async fn _get_users(&self) -> Result<Vec<User>> {
        let guard = self.data.read().await;
        Ok(guard
            .store
            .list_users()
            .await?
            .into_iter()
            .map(|u| u.into())
            .collect())
    }

    pub async fn search_users(&self, query: &str) -> Result<Vec<PublicUser>> {
        let guard = self.data.read().await;
        // NOTE: This is could be optimized later.
        let users = guard.store.list_users().await?;
        let query_lowercase = query.to_lowercase();
        let users: Vec<PublicUser> = users
            .into_iter()
            .filter(|u| u.username.to_lowercase().contains(&query_lowercase))
            .map(|u| u.into())
            .collect();
        debug!(
            "Search users with query '{}': found {} users",
            query,
            users.len()
        );
        Ok(users)
    }

    pub async fn delete_user(&self, id: UserId) -> Result<()> {
        let guard = self.data.write().await;
        guard.store.delete_friend_requests_from_user(id).await?;
        guard.store.remove_friendship(id).await?;
        guard.store.delete_user(id).await?;
        Ok(())
    }

    // FIXME: This should require some form of confirmation/authentication
    pub async fn _edit_user(&self, updated_user: User) -> Result<User> {
        let guard = self.data.write().await;
        let stored = guard.store._update_user(updated_user.into()).await?;
        Ok(stored.into())
    }

    pub async fn send_friend_request(
        &self,
        sender: UserId,
        receiver: UserId,
    ) -> Result<FriendRequestResponse> {
        let guard = self.data.write().await;
        let date_time = Utc::now();
        let row = FriendRequestRow {
            id: Uuid::new_v4(),
            sender_id: sender,
            receiver_id: receiver,
            status: FriendRequestState::Pending.to_string(),
            created_at: date_time.timestamp_millis(),
            updated_at: date_time.timestamp_millis(),
        };
        let stored = guard.store.create_friend_request(row).await?;
        Ok(FriendRequestResponse {
            request: stored.into(),
        })
    }

    pub async fn list_pending_outgoing_friend_requests(
        &self,
        user: UserId,
    ) -> Result<Vec<FriendRequest>> {
        let guard = self.data.write().await;
        let outgoing_requests: Vec<FriendRequest> = guard
            .store
            .get_outgoing_requests(user)
            .await?
            .iter()
            .map(|r| r.into())
            .collect();
        if !outgoing_requests.is_empty() {
            warn!(
                "outgoing_requests status: {:?}",
                outgoing_requests[0].status
            );
        }
        Ok(outgoing_requests)
    }

    pub async fn list_pending_incoming_friend_requests(
        &self,
        user: UserId,
    ) -> Result<Vec<FriendRequest>> {
        let guard = self.data.write().await;
        let incoming_requests: Vec<FriendRequest> = guard
            .store
            .get_incoming_requests(user)
            .await?
            .iter()
            .map(|r| r.into())
            .collect();
        if !incoming_requests.is_empty() {
            warn!(
                "incoming_requests status: {:?}",
                incoming_requests[0].status
            );
        }
        Ok(incoming_requests)
    }

    pub async fn handle_friend_request(
        &self,
        request_id: FriendRequestId,
        action: FriendRequestAction,
    ) -> Result<()> {
        let guard = self.data.write().await;
        let mut request: FriendRequestRow = guard.store.get_friend_request(request_id).await?;
        match action {
            FriendRequestAction::Accept => {
                request.status = FriendRequestState::Accepted.to_string();
                warn!("Add friend ship");
                guard
                    .store
                    .add_friendship(request.sender_id, request.receiver_id)
                    .await?;
            }
            FriendRequestAction::Reject => {
                request.status = FriendRequestState::Rejected.to_string()
            }
            FriendRequestAction::Cancel => {
                request.status = FriendRequestState::Rejected.to_string()
            }
        }

        let now = Utc::now();
        request.updated_at = now.timestamp_millis();
        guard.store.update_friend_request(request).await?;
        Ok(())
    }

    pub async fn create_expense(
        &self,
        user: UserId,
        expense_req: CreateExpenseRequest,
    ) -> Result<Expense> {
        let guard = self.data.write().await;
        if let Some(group_id) = expense_req.group_id {
            if guard
                .store
                .get_group_for_user(user, group_id)
                .await?
                .is_none()
            {
                return Err(AccessError::Forbidden.into());
            }
        } else if expense_req.payer != user && !expense_req.participants.contains(&user) {
            return Err(AccessError::Forbidden.into());
        }
        if expense_req.amount <= 0 {
            return Err(AccessError::InvalidExpense("Expense amount must be positive").into());
        }
        if expense_req.participants.is_empty() {
            return Err(AccessError::InvalidExpense("Expense needs participants").into());
        }
        let mut participants = HashSet::new();
        if expense_req
            .participants
            .iter()
            .any(|participant| !participants.insert(participant))
        {
            return Err(AccessError::InvalidExpense("Duplicate expense participant").into());
        }
        for id in std::iter::once(&expense_req.payer).chain(expense_req.participants.iter()) {
            if guard.store.get_user_by_id(*id).await?.is_none() {
                return Err(AccessError::InvalidExpense("Expense user not found").into());
            }
            if let Some(group_id) = expense_req.group_id
                && guard
                    .store
                    .get_group_for_user(*id, group_id)
                    .await?
                    .is_none()
            {
                return Err(
                    AccessError::InvalidExpense("Expense user is not a group member").into(),
                );
            }
        }
        let expense = Expense {
            id: Uuid::new_v4(),
            payer: expense_req.payer,
            participants: expense_req.participants,
            amount: expense_req.amount,
            description: expense_req.description,
            group_id: expense_req.group_id,
            created_at: chrono::Utc::now(),
        };
        let stored = guard.store.create_expense(expense.into()).await?;
        Ok(stored.into())
    }

    pub async fn get_expense(
        &self,
        user: UserId,
        expense_req: GetExpenseRequest,
    ) -> Result<Expense> {
        let guard = self.data.read().await;
        let stored = guard
            .store
            .get_expense(expense_req.id)
            .await?
            .ok_or(AccessError::ExpenseNotFound)?;
        if !guard.can_access_expense(user, &stored).await? {
            return Err(AccessError::ExpenseNotFound.into());
        }
        Ok(stored.into())
    }

    pub async fn delete_expense(
        &self,
        user: UserId,
        expense_req: DeleteExpenseRequest,
    ) -> Result<()> {
        let guard = self.data.write().await;
        let stored = guard
            .store
            .get_expense(expense_req.id)
            .await?
            .ok_or(AccessError::ExpenseNotFound)?;
        let can_delete = match stored.group_id {
            Some(group_id) => guard
                .store
                .get_group_for_user(user, group_id)
                .await?
                .is_some(),
            None => stored.participants.contains(&user),
        };
        if !can_delete {
            return Err(AccessError::ExpenseNotFound.into());
        }
        guard.store.delete_expense(expense_req.id).await?;
        Ok(())
    }

    pub async fn list_expenses_for_user(
        &self,
        user: UserId,
        user_id: UserId,
    ) -> Result<Vec<Expense>> {
        let guard = self.data.read().await;
        let rows = guard.store.list_expenses_for_user(user_id).await?;
        guard.visible_expenses(user, rows).await
    }

    pub async fn list_expenses_for_group(
        &self,
        user: UserId,
        group_id: GroupId,
    ) -> Result<Vec<Expense>> {
        let guard = self.data.read().await;
        let rows = guard.store.list_expenses_for_group(group_id).await?;
        guard.visible_expenses(user, rows).await
    }

    /// Returns per-counterparty net balances for non-group expenses only.
    /// Positive amount → counterparty owes `user_id`.
    /// Negative amount → `user_id` owes counterparty.
    pub async fn get_user_non_group_balances(
        &self,
        user: UserId,
        user_id: UserId,
    ) -> Result<Vec<BalanceEntry>> {
        if user != user_id {
            return Err(AccessError::Forbidden.into());
        }
        let expenses = self.list_expenses_for_user(user, user_id).await?;
        let non_group: Vec<Expense> = expenses
            .into_iter()
            .filter(|e| e.group_id.is_none())
            .collect();

        let mut net: HashMap<UserId, i64> = HashMap::new();

        for expense in &non_group {
            let n = expense.participants.len() as i64;
            if n == 0 {
                continue;
            }

            // Deterministic integer split: sort participants by UserId ascending;
            // first `rem` get base+1, rest get base.
            let mut sorted_participants = expense.participants.clone();
            sorted_participants.sort();

            let base = expense.amount / n;
            let rem = (expense.amount % n) as usize;

            let shares: Vec<i64> = sorted_participants
                .iter()
                .enumerate()
                .map(|(i, _)| if i < rem { base + 1 } else { base })
                .collect();

            for (participant, share) in sorted_participants.iter().zip(shares.iter()) {
                if participant == &expense.payer {
                    continue; // payer doesn't owe themselves
                }
                if expense.payer == user_id {
                    // We are the payer: participant owes us their share
                    *net.entry(*participant).or_insert(0) += *share;
                } else if participant == &user_id {
                    // We are a participant: we owe the payer our share
                    *net.entry(expense.payer).or_insert(0) -= *share;
                }
            }
        }

        Ok(net
            .into_iter()
            .filter(|(_, amount)| *amount != 0)
            .map(|(other, amount)| BalanceEntry { other, amount })
            .collect())
    }

    /// Returns the minimal settlement transfers for a group.
    /// All group expenses are included regardless of which members are involved.
    pub async fn get_group_balance_overview(
        &self,
        user: UserId,
        group_id: GroupId,
    ) -> Result<Vec<GroupBalance>> {
        let expenses: Vec<Expense> = {
            let guard = self.data.read().await;
            if guard
                .store
                .get_group_for_user(user, group_id)
                .await?
                .is_none()
            {
                return Err(AccessError::GroupNotFound.into());
            }
            guard
                .store
                .list_expenses_for_group(group_id)
                .await?
                .into_iter()
                .map(Into::into)
                .collect()
        };

        // Compute net position per member: net = paid − owed_share
        let mut net: HashMap<UserId, i64> = HashMap::new();

        for expense in &expenses {
            let n = expense.participants.len() as i64;
            if n == 0 {
                continue;
            }

            let mut sorted_participants = expense.participants.clone();
            sorted_participants.sort();

            let base = expense.amount / n;
            let rem = (expense.amount % n) as usize;

            let shares: Vec<i64> = sorted_participants
                .iter()
                .enumerate()
                .map(|(i, _)| if i < rem { base + 1 } else { base })
                .collect();

            // Payer gets the full amount credited
            *net.entry(expense.payer).or_insert(0) += expense.amount;

            // Each participant has their share debited
            for (participant, share) in sorted_participants.iter().zip(shares.iter()) {
                *net.entry(*participant).or_insert(0) -= share;
            }
        }

        // Greedy settlement: sort debtors and creditors by UserId for determinism
        let mut debtors: Vec<(UserId, i64)> = net
            .iter()
            .filter(|(_, v)| **v < 0)
            .map(|(&id, &v)| (id, -v)) // store as positive "amount to pay"
            .collect();
        let mut creditors: Vec<(UserId, i64)> = net
            .iter()
            .filter(|(_, v)| **v > 0)
            .map(|(&id, &v)| (id, v))
            .collect();

        debtors.sort_by_key(|(id, _)| *id);
        creditors.sort_by_key(|(id, _)| *id);

        let mut transfers: Vec<GroupBalance> = Vec::new();
        let mut di = 0;
        let mut ci = 0;
        while di < debtors.len() && ci < creditors.len() {
            let paid = debtors[di].1.min(creditors[ci].1);
            transfers.push(GroupBalance {
                from: debtors[di].0,
                to: creditors[ci].0,
                amount: paid,
            });
            debtors[di].1 -= paid;
            creditors[ci].1 -= paid;
            if debtors[di].1 == 0 {
                di += 1;
            }
            if creditors[ci].1 == 0 {
                ci += 1;
            }
        }

        Ok(transfers)
    }

    pub async fn create_group(&self, user: UserId, group_req: CreateGroupRequest) -> Result<Group> {
        let guard = self.data.write().await;
        let now = Utc::now();
        let group = GroupRow {
            id: Uuid::new_v4(),
            name: group_req.name,
            last_settled: i64::MIN,
            created_at: now.timestamp_millis(),
            updated_at: now.timestamp_millis(),
            deleted_at: None,
        };
        let stored = guard.store.create_group(group).await?;
        debug!("strored: {:?}", &stored);
        guard
            .store
            .add_group_member(user, stored.id, GroupRole::Admin)
            .await?;

        let mut group: Group = stored.into();
        group.members.push((user, GroupRole::Admin));

        Ok(group)
    }

    pub async fn delete_group(&self, user: UserId, group_id: GroupId) -> Result<()> {
        let guard = self.data.write().await;
        let member = guard.store.get_group_members(group_id).await?;
        if let Some(member) = member.iter().find(|&m| m.user_id.eq(&user)) {
            match member.role.as_str() {
                "Admin" => {
                    guard.store.delete_group(group_id).await?;
                    Ok(())
                }
                "Member" => Err(anyhow::anyhow!("Not Allowed to delete group")),
                _ => Err(anyhow::anyhow!("Not Allowed to delete group")),
            }
        } else {
            Err(anyhow::anyhow!("Not Allowed to delete group"))
        }
    }

    pub async fn get_group(&self, user: UserId, group_id: GroupId) -> Result<Option<Group>> {
        let guard = self.data.read().await;
        let Some(group) = guard.store.get_group_for_user(user, group_id).await? else {
            return Ok(None);
        };

        let members: Vec<(UserId, GroupRole)> = guard
            .store
            .get_group_members(group.id)
            .await?
            .iter()
            .map(|m| {
                (
                    m.user_id,
                    GroupRole::from_str(m.role.as_str()).expect("Failed to parse role..."),
                )
            })
            .collect();

        let deleted_at = group
            .deleted_at
            .map(|ts| DateTime::from_timestamp_millis(ts).unwrap_or(DateTime::<Utc>::MAX_UTC));
        let group = Group {
            id: group.id,
            name: group.name,
            last_settled: DateTime::from_timestamp_millis(group.last_settled)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            members,
            created_at: DateTime::from_timestamp_millis(group.created_at)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            updated_at: DateTime::from_timestamp_millis(group.updated_at)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            deleted_at,
        };

        Ok(Some(group))
    }

    pub async fn list_groups(&self, user: UserId) -> Result<Vec<ListGroupResponse>> {
        let guard = self.data.read().await;
        let groups = guard.store.get_groups_for_user(user).await?;
        Ok(groups
            .into_iter()
            .map(|row| {
                let group: Group = row.into();
                ListGroupResponse {
                    id: group.id,
                    name: group.name,
                    last_settled: group.last_settled,
                    created_at: group.created_at,
                    updated_at: group.updated_at,
                    deleted_at: group.deleted_at,
                }
            })
            .collect())
    }

    pub async fn new_group_member(&self, req: NewGroupMemberRequest) -> Result<()> {
        let guard = self.data.write().await;
        let group = guard.store.get_group(req.group_id).await?;

        guard
            .store
            .get_group_members(group.id)
            .await?
            .iter()
            .find(|&m| m.user_id == req.requester)
            .ok_or(anyhow::anyhow!("Not allowed to add member"))?;

        guard
            .store
            .add_group_member(req.new_member, group.id, req.role)
            .await?;
        Ok(())
    }

    pub async fn cleanup_account_sessions(&self) -> Result<()> {
        let guard = self.data.write().await;
        let now = Utc::now().timestamp_millis();
        let sessions = guard.store.get_old_account_sessions(now).await?;
        for s in sessions {
            guard.store.remove_account_session(s).await?;
        }
        Ok(())
    }
}

fn create_user_row_from_new_user(new_user: NewUser) -> UserRow {
    let now = Utc::now();
    let date_time = now.with_timezone(&FixedOffset::east_opt(0).unwrap());
    let salt = SaltString::generate(&mut OsRng);
    UserRow {
        id: Uuid::new_v4(),
        username: new_user.username.clone(),
        email: new_user.email,
        password_hash: Argon2::default()
            .hash_password(new_user.password.as_bytes(), &salt)
            .unwrap()
            .to_string(),
        created_at: date_time.timestamp_millis(),
        updated_at: date_time.timestamp_millis(),
        deleted_at: None,
    }
}

impl From<User> for UserRow {
    fn from(value: User) -> Self {
        UserRow::new(
            value.id,
            value.username,
            String::new(),                       // email Add this to user
            String::new(),                       // password_hash not stored in User
            value.created_at.timestamp_millis(), // created_at Add this to User
            value.updated_at.timestamp_millis(), // updated_at Add this to User
            None,
        )
    }
}

impl From<UserRow> for User {
    fn from(user: UserRow) -> Self {
        User {
            id: user.id,
            username: user.username,
            friends: vec![], // Friends are separate from UserRow
            email: user.email,
            created_at: DateTime::from_timestamp_millis(user.created_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
            updated_at: DateTime::from_timestamp_millis(user.updated_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
        }
    }
}

impl From<UserRow> for PublicUser {
    fn from(user: UserRow) -> Self {
        PublicUser {
            id: user.id,
            username: user.username,
        }
    }
}

impl From<FriendRequestRow> for FriendRequest {
    fn from(value: FriendRequestRow) -> Self {
        FriendRequest {
            id: value.id,
            from: value.sender_id,
            to: value.receiver_id,
            // NOTE: The following can fail if the String does not contain the correct values.
            status: common::FriendRequestState::from_str(&value.status)
                .unwrap_or(common::FriendRequestState::Pending),
            created_at: DateTime::from_timestamp_millis(value.created_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
            updated_at: DateTime::from_timestamp_millis(value.updated_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
        }
    }
}
impl From<&FriendRequestRow> for FriendRequest {
    fn from(value: &FriendRequestRow) -> Self {
        FriendRequest {
            id: value.id,
            from: value.sender_id,
            to: value.receiver_id,
            // NOTE: The following can fail if the String does not contain the correct values.
            status: common::FriendRequestState::from_str(&value.status)
                .unwrap_or(common::FriendRequestState::Pending),
            created_at: DateTime::from_timestamp_millis(value.created_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
            updated_at: DateTime::from_timestamp_millis(value.updated_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
        }
    }
}

impl From<Group> for GroupRow {
    fn from(value: Group) -> Self {
        let deleted_at = value.deleted_at.map(|ts| ts.timestamp_millis());
        GroupRow::new(
            value.id,
            value.name,
            value.last_settled.timestamp_millis(),
            value.created_at.timestamp_millis(),
            value.updated_at.timestamp_millis(),
            deleted_at,
        )
    }
}

impl From<GroupRow> for Group {
    fn from(value: GroupRow) -> Self {
        let deleted_at = value
            .deleted_at
            .map(|ts| DateTime::from_timestamp_millis(ts).unwrap_or(DateTime::<Utc>::MAX_UTC));
        Group {
            id: value.id,
            name: value.name,
            last_settled: DateTime::from_timestamp_millis(value.last_settled)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            members: vec![],
            created_at: DateTime::from_timestamp_millis(value.created_at)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            updated_at: DateTime::from_timestamp_millis(value.updated_at)
                .unwrap_or(DateTime::<Utc>::MIN_UTC),
            deleted_at,
        }
    }
}

impl From<Expense> for ExpenseRow {
    fn from(value: Expense) -> Self {
        ExpenseRow::new(
            value.id,
            value.payer,
            value.participants,
            value.amount,
            value.description,
            value.group_id,
            value.created_at.timestamp_millis(),
        )
    }
}

impl From<ExpenseRow> for Expense {
    fn from(value: ExpenseRow) -> Self {
        Expense {
            id: value.id,
            payer: value.payer,
            participants: value.participants,
            amount: value.amount,
            description: value.description,
            group_id: value.group_id,
            created_at: DateTime::from_timestamp_millis(value.created_at)
                .unwrap_or(DateTime::<Utc>::MAX_UTC),
        }
    }
}
