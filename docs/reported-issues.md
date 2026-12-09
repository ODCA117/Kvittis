# Reported issues

These are brief code-inspection notes, not runtime reproductions.

## Cannot add a group expense

- **Reported:** Adding an expense fails when a group is selected; entering a
  username without a group works.
- **Starting point:** `frontend/src/components/Dashboard.svelte:52` fetches and
  validates group members. The group form requires a loaded group, a member
  payer, and at least one checked participant before submission (line 289);
  the payer is added automatically after that check. The server additionally
  checks group membership and expense validity (`server/src/state.rs:389`).
- **Next check:** Reproduce with a selected payer and participant; note whether
  member loading fails, the button stays disabled, or the create request
  returns an error. The cause was not established by this quick inspection.

## Expense participants can be non-friends

- **Reported:** The comma-separated participant list accepts users who are not
  friends. In the no-group expense flow, expenses should not be addable with
  non-friend participants.

## Password hashes in server logs

- **Confirmed by code inspection:** SQLite user lookups log the complete
  `UserRow` at info level in `server/src/db/db_sqlite.rs:138` and `:154`;
  its debug representation includes `password_hash` (`server/src/db/mod.rs:54`).
  Login and authenticated requests trigger these lookups.
- **Also check:** Registration logs the stored row at debug level in
  `server/src/state.rs:178`. Avoid logging sensitive fields and consider
  exposure in existing logs.

## UI feedback

Additional UI feedback is pending from the reporter.
