<script>
    import { onMount, onDestroy } from 'svelte';
    import { token, currentUser, allUsers, balances, expenses, groups, isLoading } from '../lib/stores.js';
    import { createExpense, getGroup, getUser, getUserBalances, listExpensesForUser, isError } from '../lib/api.js';
    import UserInfo from './UserInfo.svelte';
    import NetBalance from './NetBalance.svelte';
    import BalancesTable from './BalancesTable.svelte';
    import ExpensesTable from './ExpensesTable.svelte';

    export let onLogout;

    // Expense form state
    let expenseAmount = '';
    let expenseDescription = '';
    let expenseParticipants = '';
    let expensePayer = '';
    let expenseGroup = '';
    let groupParticipants = [];
    let groupMembers = [];
    let loadedGroupId = '';
    let loadedToken = null;
    let loadedUserId = null;
    let loadingMembers = false;
    let membersError = '';
    let memberRequest = 0;
    let submittingExpense = false;
    let successTimer;
    let alive = true;
    let mounted = false;
    let friendIds = [];
    let friendsToken = null;
    let friendsUserId = null;
    let friendRequest = 0;
    let loadingFriends = false;
    let friendsError = '';

    let expenseError = '';
    let expenseSuccess = '';

    $: groupReady = !!expenseGroup && loadedGroupId === expenseGroup &&
        loadedToken === $token && loadedUserId === $currentUser?.id;
    $: if (mounted) loadFriends($token, $currentUser?.id);

    // Populate payer select options
    $: payerOptions = (expenseGroup
        ? groupMembers.map(id => [id, $allUsers.get(id) || id])
        : [...new Set([
            ...($token && $currentUser?.id ? [$currentUser.id] : []),
            ...(friendsToken === $token && friendsUserId === $currentUser?.id ? friendIds : [])
        ])].map(id => [id, $allUsers.get(id) || (id === $currentUser?.id && $currentUser.username) || id]))
        .sort((a, b) => a[1].localeCompare(b[1]))
        .map(([id, username]) => ({
            value: id,
            label: `${username}${id === $currentUser?.id ? ' (You)' : ''}`
        }));
    $: if (expensePayer && !payerOptions.some(option => option.value === expensePayer)) expensePayer = '';

    // Helper to get username
    function getUsername(id) {
        if ($currentUser?.id === id) return 'You';
        return $allUsers.get(id) || id;
    }

    async function loadFriends(authToken, userId) {
        const request = ++friendRequest;
        friendIds = [];
        friendsToken = null;
        friendsUserId = null;
        friendsError = '';
        loadingFriends = !!authToken && !!userId;
        if (!loadingFriends) return;

        try {
            const result = await getUser(authToken);
            if (!alive || request !== friendRequest || authToken !== $token || userId !== $currentUser?.id) return;
            if (isError(result) || result?.error) {
                friendsError = result.message || result.error;
            } else if (result?.user?.id !== userId || !Array.isArray(result.user.friends) ||
                !result.user.friends.every(id => typeof id === 'string' && id)) {
                friendsError = 'Invalid user response';
            } else {
                friendIds = result.user.friends;
                friendsToken = authToken;
                friendsUserId = userId;
            }
        } catch (e) {
            if (alive && request === friendRequest && authToken === $token && userId === $currentUser?.id) friendsError = 'Network error';
        } finally {
            if (alive && request === friendRequest && authToken === $token && userId === $currentUser?.id) loadingFriends = false;
        }
    }

    async function loadGroupMembers(groupId) {
        const request = ++memberRequest;
        const authToken = $token;
        const userId = $currentUser?.id;
        groupMembers = [];
        groupParticipants = [];
        loadedGroupId = '';
        loadedToken = null;
        loadedUserId = null;
        expensePayer = '';
        membersError = '';
        expenseError = '';
        loadingMembers = !!groupId;
        if (!groupId) return;

        try {
            const result = await getGroup(groupId, authToken);
            if (request !== memberRequest) return;
            if (authToken !== $token || userId !== $currentUser?.id) {
                membersError = 'Session changed. Please retry.';
                return;
            }
            if (isError(result) || result?.error) {
                membersError = result.message || result.error;
            } else if (result?.id !== groupId || !Array.isArray(result.members) ||
                !result.members.every(member => Array.isArray(member) && typeof member[0] === 'string' && member[0]) ||
                new Set(result.members.map(member => member[0])).size !== result.members.length ||
                !result.members.some(member => member[0] === userId)) {
                membersError = 'Invalid group membership response';
            } else {
                groupMembers = result.members.map(member => member[0]);
                loadedGroupId = groupId;
                loadedToken = authToken;
                loadedUserId = userId;
            }
        } catch (e) {
            if (request === memberRequest) membersError = 'Network error';
        } finally {
            if (request === memberRequest) loadingMembers = false;
        }
    }

    onMount(() => { mounted = true; });
    onDestroy(() => {
        alive = false;
        memberRequest++;
        friendRequest++;
        clearTimeout(successTimer);
    });

    async function handleExpenseSubmit(e) {
        e.preventDefault();
        if (submittingExpense) return;
        expenseError = '';
        expenseSuccess = '';

        const amountCents = Math.round(Number(expenseAmount || 0) * 100);
        const payerId = expensePayer || '';
        const description = expenseDescription || null;

        const participants = expenseGroup ? [...groupParticipants] : [];

        if (expenseGroup) {
            if (loadingMembers || !groupReady ||
                !groupMembers.includes(payerId) ||
                participants.some(id => !groupMembers.includes(id))) {
                expenseError = 'Please load valid group members and select a group payer';
                return;
            }
        } else {
            if (!payerOptions.some(option => option.value === payerId)) {
                expenseError = 'Please select a valid payer';
                return;
            }
            const participantNames = (expenseParticipants || '')
                .split(',')
                .map(s => s.trim())
                .filter(s => s.length > 0);

            for (const name of participantNames) {
                let userId = null;
                if ($currentUser?.username === name || $currentUser?.username.toLowerCase() === name.toLowerCase()) {
                    userId = $currentUser.id;
                } else {
                    for (const [id, uname] of $allUsers || []) {
                        if (uname === name || uname.toLowerCase() === name.toLowerCase()) {
                            userId = id;
                            break;
                        }
                    }
                }
                if (userId) {
                    participants.push(userId);
                } else {
                    expenseError = `User "${name}" not found`;
                    return;
                }
            }
        }

        if (!payerId || participants.length === 0) {
            expenseError = 'Please select a payer and add participants';
            return;
        }

        if (!participants.includes(payerId)) {
            participants.push(payerId);
        }

        const authToken = $token;
        const userId = $currentUser.id;
        submittingExpense = true;
        isLoading.set(true);
        try {
            const result = await createExpense({
                payer: payerId,
                participants,
                amount: amountCents,
                description,
                group_id: expenseGroup || null
            }, authToken);

            if (!alive || authToken !== $token || userId !== $currentUser?.id) return;
            if (isError(result)) {
                expenseError = result.message;
            } else {
                expenseAmount = '';
                expenseDescription = '';
                expenseParticipants = '';
                groupParticipants = [];
                expenseSuccess = 'Expense added successfully!';

                // Reload data
                const balancesResult = await getUserBalances(userId, authToken);
                if (!alive || authToken !== $token || userId !== $currentUser?.id) return;
                if (!isError(balancesResult)) {
                    balances.set(balancesResult);
                }

                const expensesResult = await listExpensesForUser(userId, authToken);
                if (!alive || authToken !== $token || userId !== $currentUser?.id) return;
                if (!isError(expensesResult)) {
                    expenses.set(expensesResult.sort((a, b) => {
                        const dateA = new Date(a.created_at || a.timestamp_ms);
                        const dateB = new Date(b.created_at || b.timestamp_ms);
                        return dateB - dateA;
                    }));
                }

                clearTimeout(successTimer);
                successTimer = setTimeout(() => expenseSuccess = '', 3000);
            }
        } catch (e) {
            if (alive && authToken === $token && userId === $currentUser?.id) expenseError = 'Network error';
        } finally {
            submittingExpense = false;
            isLoading.set(false);
        }
    }
</script>

<div class="dashboard">
    <div class="dashboard-layout">
        <UserInfo user={$currentUser} onLogout={onLogout} />
        <NetBalance balance={$balances} />
    </div>

    <BalancesTable balances={$balances} getUsername={getUsername} />

    <div class="card">
        <h3>Add Expense</h3>
        <form on:submit={handleExpenseSubmit} class="form">
            <div class="form-row">
                <div class="form-group">
                    <label for="expense-amount">Amount ($)</label>
                    <input
                        type="number"
                        id="expense-amount"
                        bind:value={expenseAmount}
                        step="0.01"
                        required
                    >
                </div>
                <div class="form-group">
                    <label for="expense-payer">Payer</label>
                    <select id="expense-payer" bind:value={expensePayer} disabled={submittingExpense || (expenseGroup && !groupReady)} required>
                        <option value="">Select payer...</option>
                        {#each payerOptions as option}
                            <option value={option.value}>{option.label}</option>
                        {/each}
                    </select>
                </div>
            </div>
            <div class="form-group">
                <label for="expense-description">Description</label>
                <input
                    type="text"
                    id="expense-description"
                    bind:value={expenseDescription}
                    placeholder="Pizza night"
                >
            </div>
            <div class="form-group">
                <label for="expense-group">Group (optional)</label>
                <select id="expense-group" bind:value={expenseGroup} on:change={(event) => loadGroupMembers(event.currentTarget.value)} disabled={submittingExpense}>
                    <option value="">No group</option>
                    {#each $groups as group}
                        <option value={group.id}>{group.name}</option>
                    {/each}
                </select>
            </div>
            {#if expenseGroup}
                {#if loadingMembers}
                    <p role="status">Loading group members...</p>
                {:else if membersError || !groupReady}
                    <div role="alert">
                        <p class="error-message">Could not load group members: {membersError || 'Session changed. Please retry.'}</p>
                        <button type="button" class="btn btn-secondary" on:click={() => loadGroupMembers(expenseGroup)}>Retry</button>
                    </div>
                {:else}
                    <fieldset disabled={submittingExpense}>
                        <legend>Participants</legend>
                        <p>Select at least one participant. The payer is included automatically.</p>
                        {#each groupMembers as id}
                            <label class="member-option">
                                <input type="checkbox" value={id} bind:group={groupParticipants}>
                                {getUsername(id)}
                            </label>
                        {/each}
                    </fieldset>
                {/if}
            {:else}
                {#if loadingFriends}
                    <p role="status">Loading friends...</p>
                {:else if friendsError}
                    <div role="alert">
                        <p class="error-message">Could not load friends: {friendsError}</p>
                        <button type="button" class="btn btn-secondary" on:click={() => loadFriends($token, $currentUser?.id)}>Retry</button>
                    </div>
                {/if}
                <div class="form-group">
                    <label for="expense-participants">Participants (comma separated usernames)</label>
                    <input
                        type="text"
                        id="expense-participants"
                        bind:value={expenseParticipants}
                        placeholder="alice,bob,charlie"
                        required
                    >
                </div>
            {/if}
            <button type="submit" class="btn btn-primary" disabled={submittingExpense || (expenseGroup && (!groupReady || !groupMembers.includes(expensePayer) || groupParticipants.length === 0))}>Add Expense</button>
        </form>
        {#if expenseError}
            <p class="error-message">{expenseError}</p>
        {/if}
        {#if expenseSuccess}
            <p class="success-message">{expenseSuccess}</p>
        {/if}
    </div>

    <ExpensesTable expenses={$expenses} getUsername={getUsername} />
</div>

<style>
    .member-option {
        display: block;
        margin: 0.5rem 0;
    }
</style>
