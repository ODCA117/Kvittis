# Basic expense flow

**Status: Planned. Backend correctness is the highest priority.**

The goal is for users to create group expenses, include participants, and see
who needs to pay whom.

## Backend

- [x] Validate expense amounts and participants, including duplicates and
  group membership, before storing an expense.
- [x] Make expense creation and participant inserts atomic so a failed insert
  cannot leave a partial expense.
- [x] Test creation and group balances for each member, including multiple
  expenses, uneven splits, invalid input, and failed writes.
- [x] Reject expenses with no participants. Only current members of a group
  can delete its expenses; only participants can delete non-group expenses
  (being the payer alone is not sufficient).
- [x] Keep participants immutable after creation. Changing them requires
  deleting and recreating the expense, which gives it a new ID and timestamp.

## Frontend

- [x] Fix group listing to use the server's supported action.
- [ ] Add a way to add members to a group.
- [ ] Improve participant selection for group expenses.
- [ ] Verify that each member can see group balances and that errors are
  presented clearly. Dashboard balances currently cover non-group expenses only.

## End-to-end verification

- [ ] Using SQLite, create a group, add members, create expenses with
  participants, and verify the balances from each member's account.

Recording payments and settling expenses are separate from displaying balances.
