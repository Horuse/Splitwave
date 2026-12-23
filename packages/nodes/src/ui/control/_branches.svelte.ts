import type { useSvelteFlow } from '@xyflow/svelte';
import { parsePort, selectHandle } from '../utils';
import { useControlInput } from '../state/control.svelte';

export const MIN_BRANCHES = 2;
export const MAX_BRANCHES = 8;

/** One `select k` trigger per branch a Switch or Select can grow to; hooks are
 * fixed at mount. */
export function useBranchTriggers(nodeId: string, live: boolean) {
	const triggers = live ? Array.from({ length: MAX_BRANCHES }, (_, i) => useControlInput(nodeId, selectHandle(i + 1))) : [];
	return {
		high(k: number): boolean {
			return triggers[k - 1]?.current ?? false;
		}
	};
}

/** Cables on branches past `count` would point at sockets that no longer exist. */
export function pruneBranches(flow: ReturnType<typeof useSvelteFlow>, nodeId: string, count: number): void {
	const dropped = flow
		.getEdges()
		.filter((e) => {
			const handle = e.source === nodeId ? e.sourceHandle : e.target === nodeId ? e.targetHandle : null;
			const p = parsePort(handle);
			if (p?.signal === 'audio') return p.port.kind === 'branch' && p.port.branch > count;
			return p?.signal === 'control' && Array.from({ length: MAX_BRANCHES - count }, (_, i) => selectHandle(count + i + 1)).includes(handle!);
		})
		.map((e) => ({ id: e.id }));
	if (dropped.length > 0) flow.deleteElements({ edges: dropped });
}
