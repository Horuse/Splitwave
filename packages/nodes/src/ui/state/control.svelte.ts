import { useNodeConnections } from '@xyflow/svelte';
import { getEnginePort } from '../../engine';

/** Whether any cable wired into `handle` is high; null while nothing is wired. */
export function useControlInput(nodeId: string, handle: string): { readonly current: boolean | null } {
	const engine = getEnginePort();
	const cables = useNodeConnections(() => ({ id: nodeId, handleType: 'target', handleId: handle }));
	return {
		get current() {
			const wired = cables.current;
			if (wired.length === 0) return null;
			return wired.some((c) => !!c.sourceHandle && engine.control.isHigh(c.source, c.sourceHandle));
		}
	};
}
