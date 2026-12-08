<script>
    import { onMount, onDestroy, tick } from 'svelte';
    import { token, groups, currentGroup, groupBalances, isLoading, currentUser, allUsers } from '../lib/stores.js';
    import { listGroups, createGroup, getGroup, deleteGroup, getGroupBalances, searchUsers, addGroupMember, isError, formatDateShort, centsToDollars } from '../lib/api.js';

    export let navigateTo;

    // Local state
    let newGroupName = '';
    let showCreateModal = false;
    let groupError = '';
    let groupSuccess = '';
    let selectedGroupId = null;
    let showGroupDetail = false;
    let detailRequest = 0;
    let loadingDetail = false;
    let balanceRequest = 0;
    let balanceState = 'loading';
    let balanceError = '';
    let searchRequest = 0;
    let memberQuery = '';
    let memberResults = [];
    let memberError = '';
    let memberSuccess = '';
    let searched = false;
    let searching = false;
    let addingMember = false;
    let refreshNeeded = false;
    let addedMemberIds = [];
    const pendingAdds = new Map();

    function focusDialog(node) {
        const trigger = document.activeElement;
        tick().then(() => { if (node.isConnected) node.focus(); });
        return { destroy: () => { if (trigger?.isConnected) trigger.focus(); } };
    }

    function handleDialogKeydown(event, close) {
        if (event.key === 'Escape') close();
        if (event.key !== 'Tab') return;
        const controls = event.currentTarget.querySelectorAll('button:not(:disabled), input:not(:disabled)');
        const first = controls[0];
        const last = controls[controls.length - 1];
        if (event.shiftKey && (document.activeElement === first || document.activeElement === event.currentTarget)) {
            event.preventDefault();
            last?.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
            event.preventDefault();
            first?.focus();
        }
    }

    $: availableMembers = memberResults.filter(user =>
        !addedMemberIds.includes(user.id) &&
        !$currentGroup?.members?.some(member => member[0] === user.id)
    );

    function resetMemberSearch() {
        searchRequest++;
        memberQuery = '';
        memberResults = [];
        memberError = '';
        memberSuccess = '';
        searched = false;
        searching = false;
        addingMember = false;
        refreshNeeded = false;
        addedMemberIds = [];
    }

    function memberQueryChanged() {
        if (refreshNeeded) return;
        searchRequest++;
        memberResults = [];
        memberError = '';
        searched = false;
        searching = false;
    }

    async function handleMemberSearch() {
        const query = memberQuery.trim();
        if (!query || !$token || !showGroupDetail || addingMember || refreshNeeded) return;

        const request = ++searchRequest;
        const detail = detailRequest;
        memberResults = [];
        memberError = '';
        searched = false;
        searching = true;
        try {
            const result = await searchUsers(query, $token);
            if (request !== searchRequest || detail !== detailRequest) return;
            if (isError(result) || result?.error) {
                memberError = result.message || result.error;
            } else {
                memberResults = result.user;
                searched = true;
            }
        } catch (e) {
            if (request === searchRequest && detail === detailRequest) memberError = 'Network error';
        } finally {
            if (request === searchRequest && detail === detailRequest) searching = false;
        }
    }

    async function handleAddMember(user) {
        if (addingMember || refreshNeeded || pendingAdds.has(selectedGroupId) || !$token || !showGroupDetail) return;
        const detail = detailRequest;
        const groupId = selectedGroupId;
        const authToken = $token;
        addingMember = true;
        memberError = '';
        memberSuccess = '';
        const operation = {
            user,
            promise: addGroupMember(groupId, user.id, 'Member', authToken)
                .catch(() => ({ message: 'Network error' })),
        };
        pendingAdds.set(groupId, operation);
        try {
            const result = await operation.promise;
            if (detail !== detailRequest) return;
            if (isError(result) || result?.error) {
                memberError = `Could not add ${user.username}: ${result.message || result.error}`;
                pendingAdds.delete(groupId);
                return;
            }

            addedMemberIds = [...addedMemberIds, user.id];
            memberSuccess = `${user.username} was added to the group.`;
            refreshNeeded = true;
            allUsers.update(users => new Map(users).set(user.id, user.username));
            const updatedGroup = await getGroup(groupId, authToken);
            if (detail !== detailRequest) return;
            if (isError(updatedGroup) || updatedGroup?.error) {
                memberError = `Member added, but group details could not be refreshed: ${updatedGroup.message || updatedGroup.error}`;
            } else {
                currentGroup.set(updatedGroup);
                pendingAdds.delete(groupId);
                refreshNeeded = false;
            }
        } catch (e) {
            if (detail === detailRequest) memberError = 'Member added, but group details could not be refreshed: Network error';
        } finally {
            if (detail === detailRequest) addingMember = false;
        }
    }

    async function loadGroups() {
        if (!$token) return;

        isLoading.set(true);
        try {
            const result = await listGroups($token);
            if (!isError(result)) {
                groups.set(result);
            }
        } catch (e) {
            console.error("Failed to load groups:", e);
        } finally {
            isLoading.set(false);
        }
    }

    async function handleCreateGroup(e) {
        e.preventDefault();
        groupError = '';
        groupSuccess = '';

        if (!newGroupName.trim()) {
            groupError = 'Please enter a group name';
            return;
        }

        isLoading.set(true);
        try {
            const result = await createGroup(newGroupName, $token);
            if (isError(result)) {
                groupError = result.message;
            } else {
                groupSuccess = 'Group created successfully!';
                newGroupName = '';
                showCreateModal = false;
                await loadGroups();
                setTimeout(() => groupSuccess = '', 3000);
            }
        } catch (e) {
            groupError = 'Network error';
        } finally {
            isLoading.set(false);
        }
    }

    async function loadGroupBalances(groupId) {
        const request = ++balanceRequest;
        const detail = detailRequest;
        balanceState = 'loading';
        balanceError = '';
        try {
            const result = await getGroupBalances(groupId, $token);
            if (request !== balanceRequest || detail !== detailRequest) return;
            if (isError(result) || result?.error) {
                balanceError = result.message || result.error || 'Unknown error';
                balanceState = 'error';
            } else if (!Array.isArray(result)) {
                balanceError = 'Unexpected response';
                balanceState = 'error';
            } else {
                groupBalances.set(result);
                balanceState = 'success';
            }
        } catch (e) {
            if (request === balanceRequest && detail === detailRequest) {
                balanceError = 'Network error';
                balanceState = 'error';
            }
        }
    }

    async function viewGroupDetails(groupId) {
        const detail = ++detailRequest;
        resetMemberSearch();
        selectedGroupId = groupId;
        showGroupDetail = false;
        currentGroup.set(null);
        groupBalances.set([]);
        groupError = '';
        loadingDetail = true;
        isLoading.set(true);
        const operation = pendingAdds.get(groupId);
        try {
            if (operation) {
                const addResult = await operation.promise;
                if (detail !== detailRequest) return;
                if (isError(addResult) || addResult?.error) {
                    memberError = `Could not add ${operation.user.username}: ${addResult.message || addResult.error}`;
                } else {
                    addedMemberIds = [operation.user.id];
                    memberSuccess = `${operation.user.username} was added to the group.`;
                    allUsers.update(users => new Map(users).set(operation.user.id, operation.user.username));
                }
            }
            const result = await getGroup(groupId, $token);
            if (detail !== detailRequest) return;
            if (isError(result) || result?.error) {
                const error = result.message || result.error;
                groupError = memberSuccess
                    ? `Member added, but group details could not be refreshed: ${error}. Select the group to retry.`
                    : memberError
                        ? `${memberError}. Could not load group details: ${error}`
                        : error;
            } else {
                if (operation) pendingAdds.delete(groupId);
                currentGroup.set(result);
                showGroupDetail = true;
                loadGroupBalances(groupId);
            }
        } catch (e) {
            if (detail === detailRequest) {
                groupError = memberSuccess
                    ? 'Member added, but group details could not be refreshed: Network error. Select the group to retry.'
                    : memberError
                        ? `${memberError}. Could not load group details: Network error`
                        : 'Could not load group details: Network error';
            }
        } finally {
            if (detail === detailRequest) {
                loadingDetail = false;
                isLoading.set(false);
            }
        }
    }

    async function handleDeleteGroup(groupId) {
        if (!confirm('Are you sure you want to delete this group?')) return;
        
        isLoading.set(true);
        try {
            const result = await deleteGroup(groupId, $token);
            if (isError(result)) {
                groupError = result.message;
            } else {
                groupSuccess = 'Group deleted successfully!';
                closeGroupDetail();
                await loadGroups();
                setTimeout(() => groupSuccess = '', 3000);
            }
        } catch (e) {
            groupError = 'Network error';
        } finally {
            isLoading.set(false);
        }
    }

    function closeGroupDetail() {
        detailRequest++;
        resetMemberSearch();
        selectedGroupId = null;
        showGroupDetail = false;
        currentGroup.set(null);
        groupBalances.set([]);
        if (loadingDetail) {
            loadingDetail = false;
            isLoading.set(false);
        }
    }

    onDestroy(() => {
        detailRequest++;
        searchRequest++;
        if (loadingDetail) isLoading.set(false);
    });

    // Load groups on mount
    onMount(() => {
        loadGroups();
    });

    // Helper to format date
    function formatSettledDate(dateString) {
        if (!dateString) return 'Never';
        return formatDateShort(dateString);
    }
    
    // Helper to get username from ID
    function getUsername(userId) {
        if ($currentUser?.id === userId) return 'You';
        return $allUsers?.get(userId) || userId;
    }
</script>

<div class="groups">
    <div class="card">
        <h3>Your Groups</h3>
        <div class="groups-actions">
            <button on:click={() => navigateTo('dashboard')} class="btn btn-secondary">Back to Dashboard</button>
            <button on:click={() => showCreateModal = true} class="btn btn-primary">Create Group</button>
        </div>
        
        {#if groupError}
            <p class="error-message">{groupError}</p>
        {/if}
        {#if groupSuccess}
            <p class="success-message">{groupSuccess}</p>
        {/if}

        <div class="groups-list">
            {#if $groups.length === 0}
                <p class="empty-state">No groups yet.</p>
            {:else}
                {#each $groups as group}
                    <button type="button" class="group-card" on:click={() => viewGroupDetails(group.id)}>
                        <h4>{group.name}</h4>
                        {#if group.last_settled}
                            <p>Last settled: {formatSettledDate(group.last_settled)}</p>
                        {/if}
                    </button>
                {/each}
            {/if}
        </div>
    </div>

    <!-- Create Group Modal -->
    {#if showCreateModal}
        <div class="modal-overlay">
            <button type="button" class="modal-backdrop" aria-label="Close create group" on:click={() => showCreateModal = false}></button>
            <div class="modal" role="dialog" aria-modal="true" aria-labelledby="create-group-title" tabindex="-1" use:focusDialog on:keydown={(event) => handleDialogKeydown(event, () => showCreateModal = false)}>
                <h3 id="create-group-title">Create New Group</h3>
                <form on:submit={handleCreateGroup} class="form">
                    <div class="form-group">
                        <label for="group-name">Group Name</label>
                        <input
                            type="text"
                            id="group-name"
                            bind:value={newGroupName}
                            placeholder="My Friends"
                            required
                        >
                    </div>
                    <div class="modal-actions">
                        <button type="button" on:click={() => showCreateModal = false} class="btn btn-secondary">
                            Cancel
                        </button>
                        <button type="submit" class="btn btn-primary">Create</button>
                    </div>
                </form>
            </div>
        </div>
    {/if}

    <!-- Group Detail Modal -->
    {#if showGroupDetail && $currentGroup}
        <div class="modal-overlay">
            <button type="button" class="modal-backdrop" aria-label="Close group details" on:click={closeGroupDetail}></button>
            <div class="modal group-detail" role="dialog" aria-modal="true" aria-labelledby="group-detail-title" tabindex="-1" use:focusDialog on:keydown={(event) => handleDialogKeydown(event, closeGroupDetail)}>
                <h3 id="group-detail-title">{$currentGroup.name}</h3>
                <p><strong>Members:</strong> {$currentGroup.members?.length || 0}</p>
                <p><strong>Last settled:</strong> {formatSettledDate($currentGroup.last_settled)}</p>
                
                {#if $currentGroup.members && $currentGroup.members.length > 0}
                    <div class="members-list">
                        <h4>Group Members</h4>
                        <ul>
                            {#each $currentGroup.members as member}
                                <li>
                                    {getUsername(member[0])}
                                    {#if member[1] === 'Admin'}
                                        <span class="member-role"> (Admin)</span>
                                    {:else if member[1] === 'Member'}
                                        <span class="member-role"> (Member)</span>
                                    {/if}
                                </li>
                            {/each}
                        </ul>
                    </div>
                {/if}

                <h4>Add Group Member</h4>
                <form on:submit|preventDefault={handleMemberSearch}>
                    <div class="form-group">
                        <label for="member-search">Search users by username</label>
                        <input
                            id="member-search"
                            type="search"
                            bind:value={memberQuery}
                            on:input={memberQueryChanged}
                            disabled={addingMember || refreshNeeded}
                        >
                    </div>
                    <button type="submit" class="btn btn-primary" disabled={!memberQuery.trim() || searching || addingMember || refreshNeeded}>
                        {searching ? 'Searching...' : 'Search'}
                    </button>
                </form>
                {#if memberError}
                    <p class="error-message" role="alert">{memberError}</p>
                {/if}
                {#if memberSuccess}
                    <p class="success-message" role="status">{memberSuccess}</p>
                {/if}
                {#if refreshNeeded && !addingMember}
                    <p role="status">Close and reopen this group to retry refreshing details before adding more members.</p>
                {/if}
                {#if searched}
                    {#if availableMembers.length === 0}
                        <p role="status">No users available to add.</p>
                    {:else}
                        <ul class="member-results">
                            {#each availableMembers as user (user.id)}
                                <li>
                                    {user.username}
                                    <button type="button" class="btn btn-primary" on:click={() => handleAddMember(user)} disabled={addingMember || refreshNeeded}>
                                        Add {user.username}
                                    </button>
                                </li>
                            {/each}
                        </ul>
                    {/if}
                {/if}
                
                <h4>Group Balances</h4>
                {#if balanceState === 'loading'}
                    <p role="status">Loading group balances...</p>
                {:else if balanceState === 'error'}
                    <p class="error-message" role="alert">Could not load group balances: {balanceError}</p>
                    <button type="button" class="btn btn-secondary" on:click={() => loadGroupBalances(selectedGroupId)}>Retry balances</button>
                {:else if $groupBalances.length === 0}
                    <p class="empty-state">No group balances yet.</p>
                {:else}
                    <table class="data-table">
                        <thead>
                            <tr>
                                <th>From</th>
                                <th>To</th>
                                <th>Amount</th>
                            </tr>
                        </thead>
                        <tbody>
                            {#each $groupBalances as balance}
                                <tr>
                                    <td>{getUsername(balance.from)}</td>
                                    <td>{getUsername(balance.to)}</td>
                                    <td class="{balance.amount > 0 ? 'amount-positive' : 'amount-negative'}">
                                        {centsToDollars(Math.abs(balance.amount))}
                                    </td>
                                </tr>
                            {/each}
                        </tbody>
                    </table>
                {/if}
                
                <div class="modal-actions">
                    <button on:click={closeGroupDetail} class="btn btn-secondary">Close</button>
                    <button on:click={() => handleDeleteGroup($currentGroup.id)} class="btn btn-danger">
                        Delete Group
                    </button>
                </div>
            </div>
        </div>
    {/if}
</div>

<style>
    .groups {
        max-width: 800px;
        margin: 0 auto;
        padding: 1rem;
    }
    
    .groups-actions {
        display: flex;
        gap: 0.5rem;
        margin-bottom: 1rem;
    }
    
    .card {
        background: var(--card-bg, #fff);
        border-radius: 8px;
        padding: 1.5rem;
        box-shadow: 0 2px 4px rgba(0, 0, 0, 0.1);
    }
    
    .card h3 {
        margin-top: 0;
        color: var(--text-primary, #333);
    }
    
    .groups-list {
        display: grid;
        grid-template-columns: repeat(auto-fill, minmax(250px, 1fr));
        gap: 1rem;
        margin-top: 1rem;
    }
    
    .group-card {
        background: var(--card-bg, #fff);
        border: 1px solid var(--border-color, #ddd);
        border-radius: 8px;
        padding: 1rem;
        cursor: pointer;
        transition: transform 0.2s, box-shadow 0.2s;
        text-align: left;
        width: 100%;
    }
    
    .group-card:hover {
        transform: translateY(-2px);
        box-shadow: 0 4px 8px rgba(0, 0, 0, 0.15);
    }
    
    .group-card h4 {
        margin: 0 0 0.5rem 0;
        color: var(--text-primary, #333);
    }
    
    .group-card p {
        margin: 0;
        color: var(--text-secondary, #666);
        font-size: 0.9rem;
    }
    
    .empty-state {
        text-align: center;
        padding: 1rem;
        color: var(--text-muted, #888);
    }
    
    .modal-overlay {
        position: fixed;
        top: 0;
        left: 0;
        right: 0;
        bottom: 0;
        background: rgba(0, 0, 0, 0.5);
        display: flex;
        justify-content: center;
        align-items: center;
        z-index: 1000;
    }
    
    .modal {
        position: relative;
        background: var(--card-bg, #fff);
        border-radius: 8px;
        padding: 1.5rem;
        min-width: 300px;
        max-width: 500px;
        width: 90%;
        box-shadow: 0 4px 20px rgba(0, 0, 0, 0.2);
    }

    .modal-backdrop {
        position: absolute;
        inset: 0;
        border: 0;
        background: transparent;
        cursor: pointer;
    }
    
    .modal h3 {
        margin-top: 0;
    }
    
    .form-group {
        margin-bottom: 1rem;
    }
    
    .form-group label {
        display: block;
        margin-bottom: 0.5rem;
        font-weight: 500;
    }
    
    .form-group input {
        width: 100%;
        padding: 0.5rem;
        border: 1px solid var(--border-color, #ddd);
        border-radius: 4px;
        font-size: 1rem;
    }
    
    .modal-actions {
        display: flex;
        gap: 0.5rem;
        justify-content: flex-end;
        margin-top: 1.5rem;
    }
    
    .group-detail {
        max-width: 600px;
        max-height: 90vh;
        overflow-y: auto;
    }
    
    .group-detail h4 {
        margin-top: 1rem;
        margin-bottom: 0.5rem;
    }
    
    .error-message {
        color: var(--error-color, #dc3545);
        margin: 0.5rem 0;
    }
    
    .success-message {
        color: var(--success-color, #28a745);
        margin: 0.5rem 0;
    }
    
    .data-table {
        width: 100%;
        border-collapse: collapse;
        margin-top: 1rem;
    }
    
    .data-table th,
    .data-table td {
        padding: 0.75rem;
        text-align: left;
        border-bottom: 1px solid var(--border-color, #eee);
    }
    
    .data-table th {
        background: var(--table-header-bg, #f8f9fa);
        font-weight: 600;
    }
    
    .btn {
        padding: 0.5rem 1rem;
        border: none;
        border-radius: 4px;
        cursor: pointer;
        font-size: 0.9rem;
    }
    
    .btn-primary {
        background: var(--primary-color, #007bff);
        color: white;
    }
    
    .btn-secondary {
        background: var(--secondary-color, #6c757d);
        color: white;
    }
    
    .btn-danger {
        background: var(--danger-color, #dc3545);
        color: white;
    }
    
    .amount-positive {
        color: var(--success-color, #28a745);
        font-weight: 500;
    }
    
    .amount-negative {
        color: var(--danger-color, #dc3545);
        font-weight: 500;
    }
    
    .members-list {
        margin: 1rem 0;
    }
    
    .members-list ul {
        list-style: none;
        padding: 0;
        margin: 0.5rem 0 0 0;
    }
    
    .members-list li {
        padding: 0.5rem;
        border-bottom: 1px solid var(--border-color, #eee);
    }
    
    .members-list li:last-child {
        border-bottom: none;
    }
    
    .member-role {
        color: var(--text-muted, #666);
        font-size: 0.85rem;
    }

    .member-results {
        list-style: none;
        padding: 0;
    }

    .member-results li {
        display: flex;
        align-items: center;
        justify-content: space-between;
        gap: 1rem;
        padding: 0.5rem 0;
    }
</style>
