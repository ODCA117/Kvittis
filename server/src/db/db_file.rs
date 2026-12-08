use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::debug;
use uuid::Uuid;

use common::{ExpenseId, FriendRequestId, GroupId, GroupRole, UserId};

use crate::db::{
    AccountSessionRow, ExpenseRow, FriendRequestRow, GroupMember, GroupRow, Store, UserRow,
};

/// ===============================
/// File-backed persistent state
/// ===============================
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct FileState {
    users: BTreeMap<UserId, UserRow>,
    groups: BTreeMap<GroupId, GroupRow>,
    expenses: BTreeMap<ExpenseId, ExpenseRow>,
}

/// ===============================
/// FileStore
/// ===============================
pub struct FileStore {
    path: PathBuf,
    state: Arc<RwLock<FileState>>,
}

impl FileStore {
    /// Load or create a file-backed store
    pub async fn connect(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();

        let state = if tokio::fs::try_exists(&path).await? {
            debug!("Reading FileStore from {:?}", path);
            let raw = tokio::fs::read(&path).await?;
            serde_json::from_slice(&raw)?
        } else {
            FileState::default()
        };

        Ok(Self {
            path,
            state: Arc::new(RwLock::new(state)),
        })
    }

    async fn update(&self, change: impl FnOnce(&mut FileState) + Send + 'static) -> Result<()> {
        let mut state = self.state.clone().write_owned().await;
        let path = self.path.clone();
        // Keep the lock through file commit and publication even if the caller is cancelled.
        tokio::task::spawn_blocking(move || {
            let mut candidate = state.clone();
            change(&mut candidate);
            debug!("Persisting FileStore to {:?}", path);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let tmp = path.with_extension("tmp");
            let data = serde_json::to_vec_pretty(&candidate)?;
            std::fs::write(&tmp, data)?;
            std::fs::rename(&tmp, &path)?;
            *state = candidate;
            Ok(())
        })
        .await?
    }
}

/// ===============================
/// Store implementation
/// ===============================

#[async_trait]
impl Store for FileStore {
    // -------- Users --------

    async fn create_user(&self, user: UserRow) -> Result<UserRow> {
        let candidate = user.clone();
        self.update(move |state| {
            state.users.insert(candidate.id, candidate);
        })
        .await?;
        Ok(user)
    }

    async fn get_user_by_id(&self, id: UserId) -> Result<Option<UserRow>> {
        Ok(self.state.read().await.users.get(&id).cloned())
    }

    async fn get_user_by_name(&self, name: String) -> Result<Option<UserRow>> {
        let guard = self.state.read().await;
        Ok(guard.users.values().find(|u| u.username.eq(&name)).cloned())
    }

    async fn delete_user(&self, id: UserId) -> Result<()> {
        self.update(move |state| {
            state.users.remove(&id);
        })
        .await?;
        Ok(())
    }

    async fn list_users(&self) -> Result<Vec<UserRow>> {
        Ok(self.state.read().await.users.values().cloned().collect())
    }

    async fn _update_user(&self, user: UserRow) -> Result<UserRow> {
        let candidate = user.clone();
        self.update(move |state| {
            state.users.insert(candidate.id, candidate);
        })
        .await?;
        Ok(user)
    }

    async fn get_user_friends(&self, _id: UserId) -> Result<Vec<UserId>> {
        todo!()
    }

    async fn create_friend_request(&self, request: FriendRequestRow) -> Result<FriendRequestRow> {
        Ok(request)
    }

    async fn get_friend_request(&self, _request: FriendRequestId) -> Result<FriendRequestRow> {
        todo!()
    }

    async fn get_outgoing_requests(&self, _user: UserId) -> Result<Vec<FriendRequestRow>> {
        todo!()
    }
    async fn get_incoming_requests(&self, _user: UserId) -> Result<Vec<FriendRequestRow>> {
        todo!()
    }

    async fn update_friend_request(&self, _request: FriendRequestRow) -> Result<()> {
        todo!()
    }

    async fn delete_friend_requests_from_user(&self, _user: UserId) -> Result<()> {
        todo!()
    }

    async fn add_friendship(&self, _user1: UserId, _user2: UserId) -> Result<()> {
        todo!()
    }

    async fn remove_friendship(&self, _user: UserId) -> Result<()> {
        todo!()
    }

    async fn add_account_session(&self, _session: AccountSessionRow) -> Result<()> {
        todo!()
    }

    async fn remove_account_session(&self, _id: Uuid) -> Result<()> {
        todo!()
    }

    async fn revoke_account_session(&self, _id: Uuid, _revoked_at: i64) -> Result<()> {
        todo!()
    }

    async fn get_old_account_sessions(&self, _time: i64) -> Result<Vec<Uuid>> {
        todo!()
    }

    async fn get_account_session(&self, _id: Uuid) -> Result<AccountSessionRow> {
        todo!()
    }

    // -------- Groups --------

    async fn create_group(&self, group: GroupRow) -> Result<GroupRow> {
        let candidate = group.clone();
        self.update(move |state| {
            state.groups.insert(candidate.id, candidate);
        })
        .await?;
        Ok(group)
    }

    async fn delete_group(&self, id: UserId) -> Result<()> {
        self.update(move |state| {
            state.groups.remove(&id);
        })
        .await?;
        Ok(())
    }

    async fn get_group(&self, id: GroupId) -> Result<GroupRow> {
        self.state
            .read()
            .await
            .groups
            .get(&id)
            .cloned()
            .ok_or(anyhow::anyhow!("not found"))
    }

    async fn get_groups(&self) -> Result<Vec<GroupRow>> {
        Ok(self.state.read().await.groups.values().cloned().collect())
    }

    async fn get_groups_for_user(&self, _user: UserId) -> Result<Vec<GroupRow>> {
        todo!()
    }

    async fn get_group_for_user(&self, _user: UserId, _id: GroupId) -> Result<Option<GroupRow>> {
        todo!()
    }

    async fn add_group_member(
        &self,
        _user: UserId,
        _group: GroupId,
        _role: GroupRole,
    ) -> Result<()> {
        todo!();
    }
    async fn get_group_members(&self, _group: GroupId) -> Result<Vec<GroupMember>> {
        todo!();
    }

    // -------- Expenses --------

    async fn create_expense(&self, expense: ExpenseRow) -> Result<ExpenseRow> {
        let candidate = expense.clone();
        self.update(move |state| {
            state.expenses.insert(candidate.id, candidate);
        })
        .await?;
        Ok(expense)
    }

    async fn delete_expense(&self, id: ExpenseId) -> Result<()> {
        self.update(move |state| {
            state.expenses.remove(&id);
        })
        .await?;
        Ok(())
    }

    async fn get_expense(&self, id: ExpenseId) -> Result<Option<ExpenseRow>> {
        Ok(self.state.read().await.expenses.get(&id).cloned())
    }

    async fn list_expenses_for_user(&self, user_id: UserId) -> Result<Vec<ExpenseRow>> {
        let state = self.state.read().await;
        Ok(state
            .expenses
            .values()
            .filter(|e| e.payer == user_id || e.participants.contains(&user_id))
            .cloned()
            .collect())
    }

    async fn list_expenses_for_group(&self, group_id: GroupId) -> Result<Vec<ExpenseRow>> {
        let state = self.state.read().await;
        Ok(state
            .expenses
            .values()
            .filter(|e| e.group_id == Some(group_id))
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failed_persistence_does_not_leave_an_expense() {
        let parent = std::env::temp_dir().join(format!("kvittis-{}", Uuid::new_v4()));
        let store = FileStore::connect(parent.join("store.json")).await.unwrap();
        std::fs::write(&parent, b"not a directory").unwrap();
        let user = Uuid::new_v4();
        let expense = ExpenseRow::new(Uuid::new_v4(), user, vec![user], 100, None, None, 0);

        assert!(store.create_expense(expense.clone()).await.is_err());
        assert!(store.get_expense(expense.id).await.unwrap().is_none());
        assert!(store.list_expenses_for_user(user).await.unwrap().is_empty());

        std::fs::remove_file(parent).unwrap();
    }

    #[tokio::test]
    async fn failed_rename_does_not_publish_an_expense() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("kvittis-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir)?;
        let result: Result<()> = async {
            let path = dir.join("store.json");
            let backup = dir.join("backup.json");
            let store = FileStore::connect(&path).await?;
            let user = Uuid::new_v4();
            let saved = ExpenseRow::new(Uuid::new_v4(), user, vec![user], 100, None, None, 0);
            let rejected = ExpenseRow::new(Uuid::new_v4(), user, vec![user], 200, None, None, 0);
            store.create_expense(saved.clone()).await?;

            std::fs::rename(&path, &backup)?;
            std::fs::create_dir(&path)?;
            anyhow::ensure!(store.create_expense(rejected.clone()).await.is_err());
            // Confirm the failure was after writing a complete temporary JSON file.
            let _: serde_json::Value =
                serde_json::from_slice(&std::fs::read(path.with_extension("tmp"))?)?;
            anyhow::ensure!(store.get_expense(rejected.id).await?.is_none());
            anyhow::ensure!(store.get_expense(saved.id).await?.is_some());

            std::fs::remove_dir(&path)?;
            std::fs::rename(&backup, &path)?;
            let reopened = FileStore::connect(&path).await?;
            let restored = reopened.get_expense(saved.id).await?;
            anyhow::ensure!(restored.is_some_and(|expense| expense.amount == 100));
            anyhow::ensure!(reopened.get_expense(rejected.id).await?.is_none());
            Ok(())
        }
        .await;
        std::fs::remove_dir_all(&dir)?;
        result
    }
}
