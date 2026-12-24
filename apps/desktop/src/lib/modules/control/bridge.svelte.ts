import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { Signal } from '@splitwave/nodes/engine';
import { methods as audioMethods } from '$lib/modules/audio/methods';
import { audioStore } from '$lib/modules/audio/stores.svelte';
import { methods as pipelineMethods } from '$lib/modules/pipeline/methods';
import { pipelineStore } from '$lib/modules/pipeline/stores.svelte';
import { controlStore } from './store.svelte';
import { mergePatches, patchNodes, type NodePatch } from './patches';

const SAVE_DELAY_MS = 300;

/** Carries what the engine's control layer does into this window: signals to
 * the canvas, changed settings to the open editor or, with the pipeline not
 * open, to storage. */
class ControlBridge {
	private unsaved: { pipelineId: string; patches: NodePatch[] } | null = null;
	private saveTimer: ReturnType<typeof setTimeout> | undefined;
	/** Signals that moved while a snapshot was on its way; they are newer. */
	private moved: Set<string> | null = null;
	private attachment = 0;

	async start(): Promise<UnlistenFn> {
		const unlisten = await Promise.all([
			listen<Signal[]>('control://signals', (e) => {
				if (!audioStore.editorIsLive) return;
				for (const [node, port] of e.payload) this.moved?.add(`${node}|${port}`);
				controlStore.signals.set(e.payload);
			}),
			listen<{ revision: number; patches: { nodeId: string; patch: Record<string, unknown> }[] }>('control://state', (e) => {
				controlStore.revision = e.payload.revision;
				const patches = e.payload.patches.map((p): NodePatch => [p.nodeId, p.patch]);
				audioStore.patchGraphs(patches);
				if (audioStore.runningPipelineId) this.deliver(audioStore.runningPipelineId, patches);
			}),
			listen<Record<string, string>>('control://hotkeys', (e) => {
				if (audioStore.editorIsLive) controlStore.signals.setHotkeyErrors(e.payload);
			})
		]);
		// A reloaded window meets an engine that has been counting for a while.
		const { revision } = await audioMethods.controlSnapshot();
		controlStore.revision = Math.max(controlStore.revision, revision);
		return () => {
			unlisten.forEach((fn) => fn());
			void this.save();
		};
	}

	/** The editor opened another pipeline or closed. */
	editorChanged(pipelineId: string | null): void {
		if (!this.unsaved || this.unsaved.pipelineId !== pipelineId) return;
		const { patches } = this.unsaved;
		this.unsaved = null;
		clearTimeout(this.saveTimer);
		pipelineStore.editorActions?.patchNodes(patches);
	}

	/** The canvas started or stopped showing the running pipeline. */
	async liveChanged(live: boolean): Promise<void> {
		const attachment = ++this.attachment;
		controlStore.signals.clear();
		this.moved = null;
		if (!live) return;
		for (;;) {
			const moved = (this.moved = new Set<string>());
			const snapshot = await audioMethods.controlSnapshot();
			if (attachment !== this.attachment) return;
			// A change overtook the snapshot, so its settings are already old.
			if (snapshot.revision < controlStore.revision) continue;
			this.moved = null;
			controlStore.revision = snapshot.revision;
			controlStore.signals.set(snapshot.signals.filter(([node, port]) => !moved.has(`${node}|${port}`)));
			controlStore.signals.setHotkeyErrors(snapshot.hotkeyErrors);
			pipelineStore.editorActions?.patchNodes(snapshot.states);
			return;
		}
	}

	private deliver(pipelineId: string, patches: NodePatch[]): void {
		if (pipelineStore.editorPipelineId === pipelineId) {
			pipelineStore.editorActions?.patchNodes(patches);
			return;
		}
		if (this.unsaved && this.unsaved.pipelineId !== pipelineId) void this.save();
		this.unsaved = { pipelineId, patches: mergePatches(this.unsaved?.patches ?? [], patches) };
		clearTimeout(this.saveTimer);
		this.saveTimer = setTimeout(() => void this.save(), SAVE_DELAY_MS);
	}

	private async save(): Promise<void> {
		const unsaved = this.unsaved;
		this.unsaved = null;
		clearTimeout(this.saveTimer);
		if (!unsaved) return;
		try {
			const p = await pipelineMethods.get(unsaved.pipelineId);
			if (!p) return;
			const nodes = patchNodes(p.nodes, unsaved.patches);
			// The editor opened meanwhile and saves for itself from here on.
			if (pipelineStore.editorPipelineId === p.id) pipelineStore.editorActions?.patchNodes(unsaved.patches);
			else if (nodes !== p.nodes) await pipelineStore.save({ ...p, nodes });
		} catch (e) {
			audioStore.reportError(e);
		}
	}
}

export const controlBridge = new ControlBridge();
