# Reported issues

These are brief code-inspection notes, not runtime reproductions.

## Friend search does not work

- **Reported:** Searching for a user in the Friends tab produces no useful result.
- **Starting point:** `frontend/src/components/Friends.svelte:40` calls
  `searchUsers` without importing it (line 4 imports `listUsers` instead). The
  resulting error is only logged to the browser console.
- **Also check:** `server/src/state.rs:264` matches usernames case-sensitively,
  even though the frontend's local filter is case-insensitive.

## Payer selector shows users beyond friends

- **Reported:** The payer selector exposes all users; it should show friends.
- **Starting point:** With no group selected, `frontend/src/components/Dashboard.svelte:37`
  uses the entire `allUsers` map. `frontend/src/App.svelte:93` fills that map
  using an empty search, which returns all public users.
- **Consider:** Keep the current user selectable, and retain group-member
  options when a group is selected. Login's user object has an empty `friends`
  list (`server/src/state.rs:827`); the authenticated get-user path loads the
  actual friends (`server/src/state.rs:237`).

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
