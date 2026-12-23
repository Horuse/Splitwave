import type { MidiMessage } from '../generated/MidiMessage';
import type { StatePatch } from '../generated/StatePatch';
import { evaluate, usesB, type LogicOp } from '../logic';
import type { Signal } from './control_signals.svelte';

// Twin of `src-tauri/src/audio/control/eval.rs` for pages with no engine
// behind them. Both answer to `fixtures/control.json`; change them together.

export type SimEvent =
	{ kind: 'hotkey'; key: string; pressed: boolean } | { kind: 'midi'; message: MidiMessage } | { kind: 'level'; node: string; peak: number };

export type SimAction =
	| { kind: 'state'; node: string; patch: StatePatch }
	| { kind: 'file'; node: string; action: 'play' | 'stop' | 'back' | 'forward' }
	| { kind: 'cue'; muted: boolean };

export interface SimOutput {
	signals: Signal[];
	actions: SimAction[];
}

export interface SimNodeSpec {
	id: string;
	kind: string;
	data: Record<string, any>;
}

export type SimCable = [source: string, sourcePort: string, target: string, targetPort: string];

const PULSE_MS = 50;
const CC_ON = 64;
const MAX_PASSES = 64;
const METER_LOST_MS = 500;
const FILE_PORTS = ['play', 'stop', 'back', 'forward', 'loop'];

const STATE_KEY: Record<string, string> = {
	toggle: 'on',
	cycle: 'step',
	if: 'selected',
	switch: 'selected',
	select: 'selected',
	mute: 'muted',
	audioFile: 'loopEnabled'
};

interface SimNode {
	kind: string;
	data: Record<string, any>;
	level: number;
	wasHigh: Map<string, boolean>;
	since: number | null;
	pulseUntil: number | null;
	lastAbove: number;
	lastMetered: number;
	asked: boolean | null;
}

function branchCount(n: SimNode): number {
	return n.kind === 'switch' ? n.data.outputs : n.data.inputs;
}

function edgePorts(n: SimNode): string[] {
	switch (n.kind) {
		case 'toggle':
			return ['in'];
		case 'cycle':
			return ['next', 'reset'];
		case 'switch':
		case 'select':
			return Array.from({ length: branchCount(n) }, (_, i) => `select${i + 1}`);
		case 'audioFile':
			return FILE_PORTS;
		default:
			return [];
	}
}

export class ControlSim {
	private nodes = new Map<string, SimNode>();
	private cables: SimCable[] = [];
	private signals = new Map<string, number>();
	private moved = new Map<string, number>();
	private actions: SimAction[] = [];

	/** Takes the graph as it now is; a node already here keeps what it was doing. */
	apply(nodes: SimNodeSpec[], cables: SimCable[], now: number): SimOutput {
		const old = this.nodes;
		this.nodes = new Map();
		for (const { id, kind, data } of [...nodes].sort((a, b) => (a.id < b.id ? -1 : 1))) {
			const prev = old.get(id);
			const same = prev?.kind === kind ? prev : undefined;
			const changed = JSON.stringify(same?.data) !== JSON.stringify(data);
			const restarted = !same || (kind === 'timer' && changed);
			this.nodes.set(id, {
				kind,
				data: { ...data },
				level: !same || (kind === 'keyInput' && changed) ? 0 : same.level,
				wasHigh: same?.wasHigh ?? new Map(),
				since: restarted ? null : same.since,
				pulseUntil: restarted ? null : same.pulseUntil,
				lastAbove: same?.lastAbove ?? -Infinity,
				lastMetered: same?.lastMetered ?? -Infinity,
				asked: same?.asked ?? null
			});
		}
		const known = new Set(this.cables.map((c) => c.join('|')));
		const rewired = cables.filter((c) => !known.has(c.join('|')));
		this.cables = cables;
		this.settleLogic();
		for (const [, , target, port] of rewired) this.nodes.get(target)?.wasHigh.set(port, this.isHigh(target, port));
		return this.advance(now);
	}

	handle(event: SimEvent, now: number): SimOutput {
		for (const [id, n] of this.nodes) {
			const d = n.data;
			if (n.kind === 'keyInput' && (d.source ?? 'keyboard') === 'keyboard') {
				if (event.kind === 'hotkey' && d.hotkey === event.key) n.level = event.pressed ? 1 : 0;
			} else if (n.kind === 'keyInput') {
				if (event.kind !== 'midi' || !d.midi) continue;
				const { message: m } = event;
				const bound = d.midi.device === m.device && d.midi.channel === m.channel && d.midi.kind === m.kind && d.midi.number === m.number;
				if (bound) n.level = (m.kind === 'note' ? m.value > 0 : m.value >= CC_ON) ? 1 : 0;
			} else if (n.kind === 'levelTrigger' && event.kind === 'level' && event.node === id) {
				n.lastMetered = now;
				const db = event.peak <= 1e-6 ? -Infinity : 20 * Math.log10(event.peak);
				if (db >= d.thresholdDb) {
					n.lastAbove = now;
					n.level = 1;
				} else if (now - n.lastAbove > d.holdMs) n.level = 0;
			}
		}
		return this.advance(now);
	}

	advance(now: number): SimOutput {
		for (let pass = 0; pass < MAX_PASSES; pass++) {
			this.settleLogic();
			let acted = false;
			for (const [id, n] of this.nodes) acted = this.run(id, n, now) || acted;
			if (!this.publish() && !acted) break;
		}
		const out: SimOutput = {
			signals: [...this.moved].map(([key, v]) => [...(key.split('|') as [string, string]), v]),
			actions: this.actions
		};
		this.moved = new Map();
		this.actions = [];
		return out;
	}

	/** When `advance` next has something to do; null while nothing is timed. */
	deadline(): number | null {
		let next = Infinity;
		for (const n of this.nodes.values()) {
			if (n.kind === 'levelTrigger' && n.level > 0) next = Math.min(next, n.lastMetered + METER_LOST_MS);
			if (n.kind !== 'timer') continue;
			if (n.since !== null && (n.data.mode === 'repeat' || n.level < 0.5)) next = Math.min(next, n.since + n.data.ms);
			if (n.pulseUntil !== null) next = Math.min(next, n.pulseUntil);
		}
		return next === Infinity ? null : next;
	}

	level(node: string, port: string): number {
		return this.signals.get(`${node}|${port}`) ?? 0;
	}

	/** The highest signal wired into the input; null with nothing wired. */
	private input(node: string, port: string): number | null {
		const wired = this.cables.filter((c) => c[2] === node && c[3] === port);
		return wired.length > 0 ? Math.max(...wired.map((c) => this.level(c[0], c[1]))) : null;
	}

	private isHigh(node: string, port: string): boolean {
		return (this.input(node, port) ?? 0) >= 0.5;
	}

	private settleLogic(): void {
		for (let pass = 0; pass < MAX_PASSES; pass++) if (!this.publish()) return;
	}

	private publish(): boolean {
		const next = new Map<string, number>();
		for (const [id, n] of this.nodes) {
			const emit = (port: string, on: boolean | number) => next.set(`${id}|${port}`, Number(on));
			switch (n.kind) {
				case 'keyInput':
				case 'timer':
				case 'levelTrigger':
					emit('out', n.level);
					break;
				case 'toggle':
					emit('out', n.data.on);
					break;
				case 'cycle':
					for (let k = 1; k <= n.data.steps; k++) emit(`step${k}`, k === n.data.step);
					break;
				case 'logic':
					emit('out', evaluate(n.data.op, this.isHigh(id, 'a'), this.isHigh(id, 'b')));
			}
		}
		let moved = false;
		for (const [key, v] of next) {
			if (this.signals.get(key) === v) continue;
			moved = true;
			this.moved.set(key, v);
		}
		for (const key of this.signals.keys()) {
			if (next.has(key)) continue;
			moved = true;
			this.moved.set(key, 0);
		}
		this.signals = next;
		return moved;
	}

	private run(id: string, n: SimNode, now: number): boolean {
		const d = n.data;
		const key = STATE_KEY[n.kind];
		const before = d[key];
		const levelBefore = n.level;
		const rising = edgePorts(n).filter((port) => {
			const high = this.isHigh(id, port);
			const was = n.wasHigh.get(port) ?? false;
			n.wasHigh.set(port, high);
			return high && !was;
		});
		let cue = false;

		switch (n.kind) {
			case 'toggle':
				if (rising.length > 0) d.on = !d.on;
				break;
			case 'cycle':
				for (const port of rising) d.step = port === 'next' ? (d.step % d.steps) + 1 : 1;
				break;
			case 'switch':
			case 'select':
				if (rising.length > 0) d.selected = Number(rising[rising.length - 1].slice('select'.length));
				break;
			case 'audioFile':
				for (const port of rising) {
					if (port === 'loop') d.loopEnabled = !d.loopEnabled;
					else this.actions.push({ kind: 'file', node: id, action: port as 'play' | 'stop' | 'back' | 'forward' });
				}
				break;
			case 'if': {
				const op: LogicOp = d.op ?? 'a';
				const wired = this.input(id, 'a') !== null || (usesB(op) && this.input(id, 'b') !== null);
				const result = wired ? evaluate(op, this.isHigh(id, 'a'), this.isHigh(id, 'b')) : null;
				if (result !== null && result !== n.asked) d.selected = result ? 1 : 2;
				n.asked = result;
				break;
			}
			case 'mute': {
				const wired = this.input(id, 'open');
				const open = wired === null ? null : wired >= 0.5;
				if (open !== null && open !== n.asked) {
					cue = d.muted === open && !!d.cueEnabled && !!d.cueDeviceId;
					d.muted = !open;
				}
				n.asked = open;
				break;
			}
			case 'levelTrigger':
				if (now - n.lastMetered >= METER_LOST_MS) n.level = 0;
				break;
			case 'timer':
				this.runTimer(id, n, now);
		}

		const changed = key !== undefined && d[key] !== before;
		if (changed) this.actions.push({ kind: 'state', node: id, patch: { [key]: d[key] } as StatePatch });
		if (cue) this.actions.push({ kind: 'cue', muted: d.muted });
		return changed || n.level !== levelBefore;
	}

	private runTimer(id: string, n: SimNode, now: number): void {
		if (!this.isHigh(id, 'start')) {
			n.since = n.pulseUntil = null;
			n.level = 0;
			return;
		}
		const { mode, ms } = n.data;
		const since = (n.since ??= now);
		if (n.pulseUntil !== null && now >= n.pulseUntil) {
			n.pulseUntil = null;
			n.level = 0;
		}
		if (now - since < ms) return;
		n.level = 1;
		if (mode === 'delay') return;
		const due = since + ms;
		n.since = now - due < ms ? due : now;
		n.pulseUntil = now + Math.min(PULSE_MS, ms / 2);
	}
}
