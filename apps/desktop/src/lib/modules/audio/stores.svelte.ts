import type { UnlistenFn } from '@tauri-apps/api/event';
import { BROWSER as browser } from 'esm-env';
import toast from 'svelte-french-toast';
import { open, save } from '@tauri-apps/plugin-dialog';
import { controlStore } from '$lib/modules/control/store.svelte';
import { patchNodes, type NodePatch } from '$lib/modules/control/patches';
import { methods } from './methods';
import type { AudioApplication, AudioDevice, StartPipelinePayload } from './types';
import { methods as pipelineMethods } from '$lib/modules/pipeline/methods';
import { pipelineStore } from '$lib/modules/pipeline/stores.svelte';
import { isFromFuture } from '$lib/modules/pipeline/migrations';
import type { FileRecordingNodeData, PipelineNode, RecordingFormat } from '@splitwave/nodes';
import { appSettings } from '$lib/modules/settings/stores.svelte';
import { errorStore } from '$lib/modules/error';
import { reconcilePendingChange } from './reconnect';
import { methods as trayMethods } from '$lib/modules/tray/methods';

// Mirrors `extension()` in the File Recording node: the dialog filter must
// match the encoder the node will actually write.
function recordingExtension(fmt: RecordingFormat): string {
	if (fmt.kind === 'flac') return 'flac';
	if (fmt.kind === 'opus') return 'opus';
	if (fmt.kind === 'mp3') return 'mp3';
	if (fmt.kind === 'aac') return 'm4a';
	if (fmt.kind === 'aiff') return 'aiff';
	return 'wav';
}

function pruneDanglingEdgesPayload(payload: StartPipelinePayload): StartPipelinePayload {
	const ids = new Set(payload.nodes.map((n) => n.id));
	const edges = payload.edges.filter((e) => ids.has(e.source) && ids.has(e.target));
	return edges.length === payload.edges.length ? payload : { ...payload, edges };
}

class AudioStore {
	inputDevices = $state<AudioDevice[]>([]);
	outputDevices = $state<AudioDevice[]>([]);
	audioApplications = $state<AudioApplication[]>([]);
	midiDevices = $state<string[]>([]);
	isRunning = $state(false);
	runningPipelineId = $state<string | null>(null);
	startedAt = $state<number | null>(null);
	chooseFileNodeId = $state<string | null>(null);
	pendingRetryPipelineId = $state<string | null>(null);
	pendingNodeIds = $state<Set<string>>(new Set());
	missingFilePaths = $state<Set<string>>(new Set());
	safeMode = $state(false);

	private transitions: Promise<unknown> = Promise.resolve();
	private lastGraph: StartPipelinePayload | null = null;
	private fullGraph: StartPipelinePayload | null = null;
	private reconnectTimer: ReturnType<typeof setInterval> | undefined;
	private reconnectInFlight = false;
	/** `stopped` events still to come from stops this store asked for. They are
	 * skipped: one can arrive after the next pipeline has already started. */
	private ownStops = 0;
	private unlisten: UnlistenFn | undefined;
	private unlistenSpeakerError: UnlistenFn | undefined;
	private unlistenInputError: UnlistenFn | undefined;

	/** Nodes left out of the running graph until their device, app or file returns. */
	get waitingNodes(): PipelineNode[] {
		if (!this.isRunning) return [];
		return this.fullGraph?.nodes.filter((n) => this.pendingNodeIds.has(n.id)) ?? [];
	}

	/** Whether the engine is running this pipeline, not merely some pipeline. */
	isRunningPipeline(pipelineId: string | null): boolean {
		return this.isRunning && pipelineId !== null && this.runningPipelineId === pipelineId;
	}

	/** Whether the nodes on the editor canvas are the ones making sound. */
	get editorIsLive(): boolean {
		return this.isRunningPipeline(pipelineStore.editorPipelineId);
	}

	/** Starts, stops and reconciles run one at a time: a late reconcile of one
	 * pipeline must never land on top of the next. */
	private serialize<T>(operation: () => Promise<T>): Promise<T> {
		const result = this.transitions.then(operation, operation);
		this.transitions = result.catch(() => {});
		return result;
	}

	private async stopEngine(): Promise<void> {
		this.ownStops++;
		try {
			await methods.stopPipeline();
		} catch {
			this.ownStops--;
		}
	}

	async refreshInputDevices(): Promise<void> {
		this.inputDevices = await methods.listInputDevices();
	}

	async refreshOutputDevices(): Promise<void> {
		this.outputDevices = await methods.listOutputDevices();
	}

	async refreshMidiDevices(): Promise<void> {
		this.midiDevices = await methods.listMidiDevices();
	}

	async refreshAudioApplications(): Promise<void> {
		const apps = await methods.listAudioApplications().catch(() => [] as AudioApplication[]);
		this.audioApplications = apps;
		if (apps.length === 0) return;
		methods
			.getAppIcons(apps.map((a) => a.bundleId))
			.then((icons) => {
				this.audioApplications = this.audioApplications.map((a) => (icons[a.bundleId] ? { ...a, icon: icons[a.bundleId] } : a));
			})
			.catch(() => {});
	}

	async init(): Promise<void> {
		await Promise.all([this.refreshInputDevices(), this.refreshOutputDevices()]);
		void this.refreshAudioApplications();
		this.isRunning = await methods.isPipelineRunning().catch(() => false);
		if (this.isRunning) {
			this.startedAt = Date.now();
			this.runningPipelineId = await pipelineMethods.getActivePipelineId().catch(() => null);
		}
		this.unlisten = await methods.onState((e) => {
			if (e.kind === 'started') {
				this.isRunning = true;
				this.startedAt = Date.now();
			} else if (e.kind === 'stopped') {
				if (this.ownStops > 0) {
					this.ownStops--;
					return;
				}
				if (this.pendingNodeIds.size === 0) {
					this.stopPendingReconnectLoop();
					this.isRunning = false;
					this.runningPipelineId = null;
					this.startedAt = null;
				}
			} else if (e.kind === 'error') {
				this.stopPendingReconnectLoop();
				this.pendingNodeIds = new Set();
				this.isRunning = false;
				this.runningPipelineId = null;
				this.startedAt = null;
				void this.stopEngine();
				this.reportError(e.message);
			}
		});

		methods
			.onInputError((payload) => {
				const pipelineId = this.runningPipelineId;
				return this.serialize(async () => {
					if (!this.isStillFailing(pipelineId, payload?.nodeId)) return;
					const msg = payload.error || 'Input device disconnected';
					try {
						if (!appSettings.keepRunningOnDisconnect) {
							this.stopPendingReconnectLoop();
							this.pendingNodeIds = new Set();
							this.isRunning = false;
							this.runningPipelineId = null;
							this.startedAt = null;
							await this.stopEngine();
							this.reportError(msg);
							return;
						}
						// If we have full graph, try to exclude the disconnected node and keep running
						if (this.fullGraph && payload.nodeId) {
							this.pendingNodeIds = new Set([...this.pendingNodeIds, payload.nodeId]);
							const reduced = this.buildReducedGraph(this.fullGraph, this.pendingNodeIds);
							if (reduced.nodes.length > 0) {
								try {
									await methods.reconcilePipeline(reduced);
									this.lastGraph = reduced;
									this.startPendingReconnectLoop();
									this.reportError(msg);
									return;
								} catch {
									// Reconcile failed or no working route left, fall through
								}
							}
						}
						// Stop backend to avoid orphan threads, but keep frontend active & reconnecting
						await this.stopEngine();
						this.startPendingReconnectLoop();
						this.reportError(msg);
					} catch (e: unknown) {
						this.reportError(msg);
					}
				});
			})
			.then((fn) => {
				this.unlistenInputError = fn;
			})
			.catch(() => {});

		methods
			.onSpeakerError((payload) => {
				const pipelineId = this.runningPipelineId;
				return this.serialize(async () => {
					if (!this.isStillFailing(pipelineId, payload?.nodeId)) return;
					const msg = payload?.error || 'Speaker device disconnected';
					try {
						if (!appSettings.keepRunningOnDisconnect) {
							this.stopPendingReconnectLoop();
							this.pendingNodeIds = new Set();
							this.isRunning = false;
							this.runningPipelineId = null;
							this.startedAt = null;
							await this.stopEngine();
							this.reportError(msg);
							return;
						}
						if (this.fullGraph && payload?.nodeId) {
							this.pendingNodeIds = new Set([...this.pendingNodeIds, payload.nodeId]);
							const reduced = this.buildReducedGraph(this.fullGraph, this.pendingNodeIds);
							if (reduced.nodes.length > 0) {
								try {
									await methods.reconcilePipeline(reduced);
									this.lastGraph = reduced;
									this.startPendingReconnectLoop();
									this.reportError(msg);
									return;
								} catch {
									// Reconcile failed (e.g. no valid route left)
								}
							}
						}
						// Stop backend to avoid orphan threads, but keep frontend active & reconnecting
						await this.stopEngine();
						this.startPendingReconnectLoop();
						this.reportError(msg);
					} catch (e: unknown) {
						this.reportError(msg);
					}
				});
			})
			.then((fn) => {
				this.unlistenSpeakerError = fn;
			})
			.catch(() => {});
	}

	/** An error queued behind a switch may belong to the pipeline that was
	 * stopped, and a repeated event to a node already being handled. */
	private isStillFailing(pipelineId: string | null, nodeId: string | undefined): boolean {
		if (!this.isRunning || this.runningPipelineId !== pipelineId) return false;
		if (!nodeId) return true;
		return !this.pendingNodeIds.has(nodeId) && (this.fullGraph?.nodes.some((n) => n.id === nodeId) ?? true);
	}

	/** Runs a pipeline, stopping whichever other one is running. Resolves to
	 * true when the open editor has to answer a file request. */
	activatePipeline(pipelineId: string, graph: StartPipelinePayload): Promise<boolean> {
		const stamped = { ...graph, controlRevision: controlStore.revision };
		return this.serialize(() => this.activate(pipelineId, stamped));
	}

	private async activate(pipelineId: string, graph: StartPipelinePayload): Promise<boolean> {
		if (this.isRunning && this.runningPipelineId === pipelineId) return false;
		if (this.runningPipelineId !== null) await this.deactivate();
		this.chooseFileNodeId = null;
		this.safeMode = false;
		this.lastGraph = graph;
		this.fullGraph = graph;
		const excluded = appSettings.keepRunningOnDisconnect ? await this.unresolvedInputIds(graph) : new Set<string>();
		this.pendingNodeIds = excluded;
		const toStart = excluded.size > 0 ? this.buildReducedGraph(graph, excluded) : graph;
		// The `started` event can arrive before the command returns.
		this.runningPipelineId = pipelineId;
		try {
			await methods.startPipeline(toStart);
			this.lastGraph = toStart;
			if (excluded.size > 0) {
				this.startPendingReconnectLoop();
			}
		} catch (e) {
			if (!this.isRunning) this.runningPipelineId = null;
			const handled = await this.handleStartError(e, pipelineId, graph);
			if (handled) return handled === 'editor';
			this.stopPendingReconnectLoop();
			this.pendingNodeIds = new Set();
			this.isRunning = false;
			this.runningPipelineId = null;
			this.startedAt = null;
			await this.stopEngine();
			throw e;
		}
		await pipelineMethods.setActivePipelineId(pipelineId).catch(() => {});
		return false;
	}

	/** Routes a `choose-file` error. With the editor open its File Recording
	 * node owns the dialog (and writes the path back into the editor state);
	 * elsewhere the store opens the dialog and persists the choice itself. */
	private async handleStartError(e: unknown, pipelineId: string, graph: StartPipelinePayload): Promise<'editor' | 'handled' | null> {
		const nodeId = this.chooseFileNodeIdFrom(e);
		if (!nodeId) return null;
		// The tray panel can start a pipeline other than the one open in the editor.
		if (pipelineStore.editorPipelineId === pipelineId) {
			this.chooseFileNodeId = nodeId;
			this.pendingRetryPipelineId = pipelineId;
			return 'editor';
		}
		const next = await this.promptRecordingFile(pipelineId, graph, nodeId);
		if (!next) return 'handled';
		return (await this.activate(pipelineId, next)) ? 'editor' : 'handled';
	}

	private chooseFileNodeIdFrom(e: unknown): string | null {
		const msg = e instanceof Error ? e.message : String(e);
		const m = /choose-file \(node ([^)]+)\)/.exec(msg);
		return m ? m[1] : null;
	}

	/** Opens the save dialog for a recording node and returns the graph with the
	 * chosen path applied, or `null` when the user cancels. Persists the path so
	 * a later activation from the list won't prompt again. Append mode picks an
	 * existing file instead of asking for a new one. */
	private async promptRecordingFile(pipelineId: string, graph: StartPipelinePayload, nodeId: string): Promise<StartPipelinePayload | null> {
		const node = graph.nodes.find((n) => n.id === nodeId);
		if (!node) return null;
		const data = node.data as FileRecordingNodeData;
		const ext = recordingExtension(data.format);
		const append = data.mode === 'append';
		// A start from the tray panel may find this window hidden.
		await trayMethods.showMainWindow().catch(() => {});
		let path: string | null;
		if (append) {
			const picked = await open({
				title: 'Choose recording to append to',
				multiple: false,
				filters: [{ name: ext.toUpperCase(), extensions: [ext] }]
			});
			path = typeof picked === 'string' ? picked : null;
		} else {
			path = await save({ title: 'Save recording', filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
		}
		if (!path) return null;
		// A fresh path can be written unconditionally; only append keeps the
		// "extend this file" intent, everything else lands as a plain overwrite.
		const mode = append ? 'append' : 'overwrite';
		const patchNode = (n: PipelineNode): PipelineNode => (n.id === nodeId ? { ...n, data: { ...n.data, filePath: path, mode } } : n);
		void pipelineMethods
			.get(pipelineId)
			.then((p) => {
				if (!p) return;
				const nodes = p.nodes.map(patchNode);
				return pipelineMethods.save({ ...p, nodes, updatedAt: Date.now() });
			})
			.catch(() => {});
		return { ...graph, nodes: graph.nodes.map(patchNode) };
	}

	/** Explicit user stop: unlike an engine-reported `stopped`/`error` event
	 * (handled in `init()`), this also forgets the persisted active pipeline
	 * so a future launch doesn't try to auto-activate it again. */
	deactivatePipeline(): Promise<void> {
		return this.serialize(() => this.deactivate());
	}

	private async deactivate(): Promise<void> {
		this.stopPendingReconnectLoop();
		this.pendingNodeIds = new Set();
		this.isRunning = false;
		this.runningPipelineId = null;
		this.startedAt = null;
		await this.stopEngine();
		await pipelineMethods.setActivePipelineId(null).catch(() => {});
	}

	/** Restores the pipeline that was active when the app last closed (or the
	 * PC last rebooted). Any App Audio / Audio File source not available yet
	 * is left out of the initial start and reconnected later by the polling
	 * loop once it becomes available. */
	autoActivateOnLaunch(): Promise<void> {
		return this.serialize(() => this.autoActivate());
	}

	private async autoActivate(): Promise<void> {
		const crashGuard = browser && window.localStorage.getItem('splitwave:boot_audio_crash_guard') === 'true';
		if (errorStore.hadPreviousCrash || crashGuard) {
			this.safeMode = true;
			if (browser) window.localStorage.removeItem('splitwave:boot_audio_crash_guard');
			this.reportError(new Error('Safe Mode: Auto-starting previous pipeline was skipped because Splitwave crashed last time.'));
			return;
		}

		const id = await pipelineMethods.getActivePipelineId().catch(() => null);
		if (!id) return;
		const p = await pipelineMethods.get(id).catch(() => null);
		if (!p || isFromFuture(p)) return;
		const full: StartPipelinePayload = { nodes: p.nodes, edges: p.edges, controlRevision: controlStore.revision };
		this.fullGraph = full;
		const excluded = appSettings.keepRunningOnDisconnect ? await this.unresolvedInputIds(full) : new Set<string>();
		this.pendingNodeIds = excluded;
		const reduced = this.buildReducedGraph(full, excluded);
		if (browser) window.localStorage.setItem('splitwave:boot_audio_crash_guard', 'true');
		this.runningPipelineId = id;
		try {
			await methods.startPipeline(reduced);
		} catch (e) {
			this.runningPipelineId = null;
			if (browser) window.localStorage.removeItem('splitwave:boot_audio_crash_guard');
			this.reportError(e);
			return;
		}
		setTimeout(() => {
			if (browser) window.localStorage.removeItem('splitwave:boot_audio_crash_guard');
		}, 4000);
		this.lastGraph = reduced;
		if (excluded.size > 0) {
			this.startPendingReconnectLoop();
		}
	}

	/** Which input nodes in `full` can't resolve right now: an App Audio node
	 * whose bundle isn't currently running, or an Audio File node whose path
	 * doesn't exist on disk. Building this list also refreshes the app list,
	 * since a stale snapshot would wrongly exclude/include nodes. */
	private async unresolvedInputIds(full: StartPipelinePayload): Promise<Set<string>> {
		await Promise.all([this.refreshInputDevices(), this.refreshOutputDevices(), this.refreshAudioApplications()]);
		const running = new Set(this.audioApplications.map((a) => a.bundleId));
		const inputIds = new Set(this.inputDevices.map((d) => d.id));
		const outputIds = new Set(this.outputDevices.map((d) => d.id));
		const unresolved = new Set<string>();
		const filePaths = new Set<string>();
		for (const n of full.nodes) {
			if (n.kind === 'appAudio') {
				const bundleId = (n.data as { bundleId: string | null }).bundleId;
				if (bundleId && !running.has(bundleId)) unresolved.add(n.id);
			} else if (n.kind === 'microphone') {
				const deviceId = (n.data as { deviceId: string | null }).deviceId;
				if (deviceId && !inputIds.has(deviceId)) unresolved.add(n.id);
			} else if (n.kind === 'speaker') {
				const deviceId = (n.data as { deviceId: string | null }).deviceId;
				if (deviceId && !outputIds.has(deviceId)) unresolved.add(n.id);
			} else if (n.kind === 'audioFile') {
				const filePath = (n.data as { filePath: string | null }).filePath;
				if (filePath) filePaths.add(filePath);
			}
		}
		const stillMissing = new Set<string>();
		await Promise.all(
			[...filePaths].map(async (path) => {
				const exists = await methods.pathExists(path).catch(() => true);
				if (!exists) stillMissing.add(path);
			})
		);
		this.missingFilePaths = stillMissing;
		for (const n of full.nodes) {
			if (n.kind === 'audioFile') {
				const filePath = (n.data as { filePath: string | null }).filePath;
				if (filePath && stillMissing.has(filePath)) unresolved.add(n.id);
			}
		}
		return unresolved;
	}

	private buildReducedGraph(full: StartPipelinePayload, excludeIds: Set<string>): StartPipelinePayload {
		if (excludeIds.size === 0) return full;
		const nodes: PipelineNode[] = full.nodes.filter((n) => !excludeIds.has(n.id));
		return pruneDanglingEdgesPayload({ ...full, nodes });
	}

	private startPendingReconnectLoop(): void {
		this.stopPendingReconnectLoop();
		this.reconnectTimer = setInterval(() => {
			void this.tryReconnectPending();
		}, 3000);
	}

	private stopPendingReconnectLoop(): void {
		if (this.reconnectTimer !== undefined) {
			clearInterval(this.reconnectTimer);
			this.reconnectTimer = undefined;
		}
	}

	private async tryReconnectPending(): Promise<void> {
		if (this.reconnectInFlight) return;
		if (!appSettings.keepRunningOnDisconnect || this.pendingNodeIds.size === 0 || !this.fullGraph || !this.isRunning) {
			this.stopPendingReconnectLoop();
			return;
		}
		this.reconnectInFlight = true;
		try {
			await this.serialize(() => this.reconnectPending());
		} finally {
			this.reconnectInFlight = false;
		}
	}

	private async reconnectPending(): Promise<void> {
		// A stop or switch may have run while this was queued.
		if (!this.isRunning || !this.fullGraph || this.pendingNodeIds.size === 0) return;
		const stillUnresolved = await this.unresolvedInputIds(this.fullGraph);
		const reduced = this.buildReducedGraph(this.fullGraph, stillUnresolved);
		const result = await reconcilePendingChange(this.pendingNodeIds, stillUnresolved, reduced, methods.reconcilePipeline, methods.startPipeline);
		if (result !== 'applied') return;
		this.pendingNodeIds = stillUnresolved;
		this.lastGraph = reduced;
		if (stillUnresolved.size === 0) this.stopPendingReconnectLoop();
	}

	/** Reopens every device of the running pipeline at the current engine
	 * sample rate and buffer size. No-op when nothing is running. */
	applyEngineFormat(): Promise<void> {
		return this.serialize(async () => {
			if (!this.isRunning || !this.fullGraph) return;
			await this.restart(this.fullGraph);
		});
	}

	/** Apply a new graph to the running pipeline. Uses `reconcile_pipeline`,
	 * which diffs the new graph and only touches what changed — input
	 * streams stay alive across edits when their spec is unchanged.
	 * Falls back to stop + start if the pipeline isn't running. */
	restartPipeline(pipelineId: string, graph: StartPipelinePayload): Promise<void> {
		// Before the wait: the control layer may move on while this is queued.
		const stamped = { ...graph, controlRevision: controlStore.revision };
		return this.serialize(async () => {
			if (this.runningPipelineId !== pipelineId) return;
			await this.restart(stamped);
		});
	}

	private async restart(graph: StartPipelinePayload): Promise<void> {
		this.fullGraph = graph;
		this.pendingNodeIds = new Set([...this.pendingNodeIds].filter((id) => graph.nodes.some((n) => n.id === id)));
		if (this.pendingNodeIds.size === 0) {
			this.stopPendingReconnectLoop();
		}
		const toRun = appSettings.keepRunningOnDisconnect && this.pendingNodeIds.size > 0 ? this.buildReducedGraph(graph, this.pendingNodeIds) : graph;
		this.lastGraph = toRun;
		let reconcileErr: unknown;
		try {
			await methods.reconcilePipeline(toRun);
			return;
		} catch (e) {
			reconcileErr = e;
		}
		const msg = reconcileErr instanceof Error ? reconcileErr.message : String(reconcileErr);
		if (msg.includes('not running')) {
			try {
				await methods.startPipeline(toRun);
			} catch (e) {
				if (this.routeStartError(e)) return;
				this.stopPendingReconnectLoop();
				this.isRunning = false;
				this.runningPipelineId = null;
				this.startedAt = null;
				await this.stopEngine();
				throw e;
			}
		} else {
			if (this.routeStartError(reconcileErr)) return;
			this.stopPendingReconnectLoop();
			this.isRunning = false;
			this.runningPipelineId = null;
			this.startedAt = null;
			await this.stopEngine();
			throw reconcileErr;
		}
	}

	private routeStartError(e: unknown): boolean {
		const nodeId = this.chooseFileNodeIdFrom(e);
		if (!nodeId || !this.editorIsLive) return false;
		this.chooseFileNodeId = nodeId;
		this.pendingRetryPipelineId = null;
		return true;
	}

	/** Settings the engine changed itself, so a later restart keeps them. */
	patchGraphs(patches: NodePatch[]): void {
		if (this.fullGraph) this.fullGraph = { ...this.fullGraph, nodes: patchNodes(this.fullGraph.nodes, patches) };
		if (this.lastGraph) this.lastGraph = { ...this.lastGraph, nodes: patchNodes(this.lastGraph.nodes, patches) };
	}

	reportError(e: unknown): void {
		toast.error(e instanceof Error ? e.message : String(e));
	}

	destroy(): void {
		this.unlisten?.();
		this.unlisten = undefined;
		this.unlistenSpeakerError?.();
		this.unlistenSpeakerError = undefined;
		this.unlistenInputError?.();
		this.unlistenInputError = undefined;
	}
}

export const audioStore = new AudioStore();
