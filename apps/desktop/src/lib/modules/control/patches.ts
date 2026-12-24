export type NodePatch = [nodeId: string, patch: Record<string, unknown>];

export function mergePatches(older: NodePatch[], newer: NodePatch[]): NodePatch[] {
	const merged = new Map(older);
	for (const [id, patch] of newer) merged.set(id, { ...merged.get(id), ...patch });
	return [...merged];
}

/** Returns `nodes` itself when no patch changes anything. */
export function patchNodes<N extends { id: string; data: object }>(nodes: N[], patches: NodePatch[]): N[] {
	const byId = new Map(mergePatches([], patches));
	let changed = false;
	const next = nodes.map((n) => {
		const patch = byId.get(n.id);
		const data = n.data as Record<string, unknown>;
		if (!patch || Object.entries(patch).every(([k, v]) => data[k] === v)) return n;
		changed = true;
		return { ...n, data: { ...data, ...patch } };
	});
	return changed ? next : nodes;
}
