import { methods } from './methods';
import type { NodePatch } from '$lib/modules/control/patches';
import type { NodeKind, Pipeline } from '@splitwave/nodes';

export type ClipboardNode = {
	kind: NodeKind;
	data: Record<string, unknown>;
	/** Offset from the copied group's top-left corner. */
	dx: number;
	dy: number;
};

/** Endpoints are indices into `ClipboardEntry.nodes`; ids are minted on paste. */
export type ClipboardEdge = {
	source: number;
	target: number;
	sourceHandle?: string;
	targetHandle?: string;
};

export type ClipboardEntry = {
	/** Top-left of the copied group in flow coordinates; paste offsets from here. */
	origin: { x: number; y: number };
	nodes: ClipboardNode[];
	edges: ClipboardEdge[];
};

export type EditorActions = {
	addNode: (kind: NodeKind, position?: { x: number; y: number }) => void;
	addNodeWithData: (kind: NodeKind, data: Record<string, unknown>, position?: { x: number; y: number }) => void;
	patchNodes: (patches: NodePatch[]) => void;
	getSnapshot: () => Pipeline | null;
	revertToSnapshot: (p: Pipeline) => void;
	undo: () => void;
	redo: () => void;
	copySelection: () => void;
	paste: () => void;
	selectAll: () => void;
	canUndo: () => boolean;
	canRedo: () => boolean;
};

class PipelineStore {
	pipelines = $state<Pipeline[]>([]);
	editorActions = $state<EditorActions | null>(null);
	/** Id of the pipeline open in the editor. */
	editorPipelineId = $state<string | null>(null);
	clipboard = $state<ClipboardEntry | null>(null);
	/** Wall-clock millis of the last successful auto-save. `0` before any. */
	lastSavedAt = $state<number>(0);

	async refresh(): Promise<void> {
		this.pipelines = await methods.list();
	}

	async save(p: Pipeline): Promise<void> {
		await methods.save(p);
		this.lastSavedAt = Date.now();
		await this.refresh();
	}

	async remove(id: string): Promise<void> {
		await methods.remove(id);
		await this.refresh();
	}
}

export const pipelineStore = new PipelineStore();
