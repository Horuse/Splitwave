// Every socket is named `<signal>:<port>`. This module is the only place that
// builds or reads that format; the engine parses the same grammar in
// `src-tauri/src/audio/port.rs`.

export type Signal = 'audio' | 'control' | 'midi';

export type AudioPort =
	| { kind: 'main' }
	| { kind: 'channel'; ch: number }
	| { kind: 'stereo'; ch: number }
	| { kind: 'peer'; peer: string; ch: number | null }
	| { kind: 'sidechain' }
	| { kind: 'pluginSidechain'; n: number }
	| { kind: 'branch'; branch: number; port: AudioPort };

export type Port = { signal: 'audio'; port: AudioPort } | { signal: 'control' | 'midi'; name: string };

/** A node's whole bus. */
export const MAIN_HANDLE = 'audio:main';
export const SIDECHAIN_HANDLE = 'audio:sidechain';

/** A plugin's sidechain input, 1-based. A compressor's own sidechain is `SIDECHAIN_HANDLE`. */
export function pluginSidechainHandle(n: number): string {
	return `audio:sidechain${n}`;
}

/** One channel, 1-based. */
export function channelHandle(ch: number): string {
	return `audio:ch${ch}`;
}

/** A WebRTC peer's mix, or one of its channels counted from zero. */
export function peerHandle(peer: string, ch?: number): string {
	return ch === undefined ? `audio:peer:${peer}` : `audio:peer:${peer}:${ch}`;
}

/** Channel `ch` of output `branch` on an If or Switch, both 1-based. */
export function branchHandle(branch: number, ch: number): string {
	return `audio:branch${branch}:ch${ch}`;
}

export function controlHandle(name: string): string {
	return `control:${name}`;
}

export const MIDI_IN = 'midi:in';
export const MIDI_OUT = 'midi:out';

export const CONTROL_IN = controlHandle('in');
export const CONTROL_OUT = controlHandle('out');
/** High lets a Mute's audio through, low silences it. */
export const OPEN_HANDLE = controlHandle('open');
/** The inputs an If's logic operator reads. */
export const A_HANDLE = controlHandle('a');
export const B_HANDLE = controlHandle('b');

/** Rising edge moves a Cycle one step on, or back to its first step. */
export const NEXT_HANDLE = controlHandle('next');
export const RESET_HANDLE = controlHandle('reset');
/** A Timer runs while this is high. */
export const START_HANDLE = controlHandle('start');

/** High while a Cycle sits on step `k`. */
export function stepHandle(k: number): string {
	return controlHandle(`step${k}`);
}

/** Rising edge picks output `k` of a Switch. */
export function selectHandle(k: number): string {
	return controlHandle(`select${k}`);
}

const INDEX = /^[1-9]\d*$/;

function parseAudioPort(port: string): AudioPort | null {
	if (port === 'main') return { kind: 'main' };
	if (port === 'sidechain') return { kind: 'sidechain' };
	const pluginSidechain = /^sidechain(.*)$/.exec(port);
	if (pluginSidechain && INDEX.test(pluginSidechain[1])) return { kind: 'pluginSidechain', n: Number(pluginSidechain[1]) };
	const branch = /^branch([^:]*):(.*)$/.exec(port);
	if (branch) {
		const inner = parseAudioPort(branch[2]);
		if (!INDEX.test(branch[1]) || !inner || inner.kind === 'branch') return null;
		return { kind: 'branch', branch: Number(branch[1]), port: inner };
	}
	const peer = /^peer:([^:]+)(?::(\d+))?$/.exec(port);
	if (peer) return { kind: 'peer', peer: peer[1], ch: peer[2] === undefined ? null : Number(peer[2]) };
	const indexed = /^(ch|st)(.*)$/.exec(port);
	if (indexed && INDEX.test(indexed[2])) {
		return { kind: indexed[1] === 'ch' ? 'channel' : 'stereo', ch: Number(indexed[2]) };
	}
	return null;
}

export function parsePort(handle: string | null | undefined): Port | null {
	if (!handle) return null;
	const sep = handle.indexOf(':');
	if (sep < 0) return null;
	const rest = handle.slice(sep + 1);
	switch (handle.slice(0, sep)) {
		case 'audio': {
			const port = parseAudioPort(rest);
			return port && { signal: 'audio', port };
		}
		case 'control':
			return rest ? { signal: 'control', name: rest } : null;
		case 'midi':
			return rest ? { signal: 'midi', name: rest } : null;
		default:
			return null;
	}
}

export function signalOf(handle: string | null | undefined): Signal | null {
	return parsePort(handle)?.signal ?? null;
}

/** The 1-based channel a `channelHandle` addresses, or null for any other port. */
export function channelOf(handle: string | null | undefined): number | null {
	const p = parsePort(handle);
	return p?.signal === 'audio' && p.port.kind === 'channel' ? p.port.ch : null;
}

/** The 1-based channel a channel handle addresses, looking through a branch;
 * with `branch` given, only that branch's handles count. */
export function branchChannelOf(handle: string | null | undefined, branch?: number): number | null {
	const p = parsePort(handle);
	if (p?.signal !== 'audio') return null;
	let port = p.port;
	if (port.kind === 'branch') {
		if (branch !== undefined && port.branch !== branch) return null;
		port = port.port;
	} else if (branch !== undefined) return null;
	return port.kind === 'channel' ? port.ch : null;
}

/** A cable joins two sockets of the same signal; audio never lands on a control input. */
export function canConnect(source: string | null | undefined, target: string | null | undefined): boolean {
	const signal = signalOf(source);
	return signal !== null && signal === signalOf(target);
}
