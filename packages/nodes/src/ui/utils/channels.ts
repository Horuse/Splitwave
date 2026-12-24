import { channelHandle, channelOf, parsePort } from './handles';

// Curated categorical palette — vibrant mid-tones that stay legible on both
// light and dark backgrounds. ch1/ch2 keep the DAW-familiar red/blue; the rest
// are distinct hues, cycling for wide channel counts.
const CHANNEL_PALETTE = [
	'#ef4444', // red   (L)
	'#3b82f6', // blue  (R)
	'#22c55e', // green
	'#f59e0b', // amber
	'#a855f7', // purple
	'#ec4899', // pink
	'#14b8a6', // teal
	'#f97316', // orange
	'#8b5cf6', // violet
	'#06b6d4', // cyan
	'#84cc16', // lime
	'#e11d48', // rose
	'#0ea5e9', // sky
	'#d946ef', // fuchsia
	'#10b981', // emerald
	'#eab308' // yellow
];

const NEUTRAL = '#a3a3a3';
const MIDI_COLOR = '#e879f9';

export function channelColor(index: number): string {
	return CHANNEL_PALETTE[index % CHANNEL_PALETTE.length];
}

export function channelLabel(index: number, total: number): string {
	if (total === 2) return index === 0 ? 'L' : 'R';
	return `ch${index + 1}`;
}

// Darken a #rrggbb hex toward black by `factor` (0..1).
export function darken(hex: string, factor = 0.6): string {
	const n = parseInt(hex.slice(1), 16);
	const r = Math.round(((n >> 16) & 255) * factor);
	const g = Math.round(((n >> 8) & 255) * factor);
	const b = Math.round((n & 255) * factor);
	return `#${((1 << 24) | (r << 16) | (g << 8) | b).toString(16).slice(1)}`;
}

// The `.handle` class forces a neutral background/border with `!important`;
// inline styles must also use `!important` to tint a handle. Border is a darker
// shade of the fill, derived automatically.
export function handleStyle(color: string): string {
	const edge = darken(color);
	return `background:${color} !important;border:1px solid ${edge} !important;--tw-ring-color:${edge}`;
}

// Matches the connector pin on the cable end, so the two read as one seated joint.
const PIN_SHAPE = 'width:5px !important;height:10px !important;border-radius:2px !important;';

// Nudge a handle from the padded content edge onto the node's outer border
// (node padding is 1rem). Avoids the negative-margin "overhang" rows, which
// desynced the visible dot from its clickable connection target.
function edgeOffset(side: 'source' | 'target'): string {
	return side === 'source' ? 'right:-1rem !important;' : 'left:-1rem !important;';
}

export function handleEdgeStyle(color: string, side: 'source' | 'target'): string {
	return `${handleStyle(color)};${PIN_SHAPE}${edgeOffset(side)}`;
}

// Control cables are dashed while idle and their sockets diamonds, so the
// signal reads from the shape alone: colour already means "which channel".
// The handle itself is a bare hit area; `_control_socket.svelte` draws the diamond.
export const CONTROL_DASH = '4 3';
const SOCKET_AREA = 'width:14px !important;height:14px !important;background:transparent !important;border:none !important;';

export function controlEdgeStyle(side: 'source' | 'target'): string {
	return `${SOCKET_AREA}${edgeOffset(side)}`;
}

/** MIDI sockets are round, next to the flat pins of audio and the diamonds of control. */
export function midiEdgeStyle(side: 'source' | 'target'): string {
	return `${handleStyle(MIDI_COLOR)};width:10px !important;height:10px !important;border-radius:9999px !important;${edgeOffset(side)}`;
}

/** An action input sits on the node's top border, `lift` px above the
 * button it presses, so its cable never runs under the node. */
export function controlTopStyle(lift: number): string {
	return `${SOCKET_AREA}top:${-lift - 7}px !important;`;
}

export interface Slot {
	id: string;
	ch: number;
	occupied: boolean;
}

/** Edge colour for a source handle: per-channel handles take their channel's
 * colour, MIDI has one of its own, bus and per-peer mixes stay neutral. */
export function handleColor(handle: string | null | undefined): string {
	const p = parsePort(handle);
	if (p?.signal === 'midi') return MIDI_COLOR;
	if (p?.signal !== 'audio') return NEUTRAL;
	const port = p.port.kind === 'branch' ? p.port.port : p.port;
	if (port.kind === 'channel') return channelColor(port.ch - 1);
	// A peer's channels count from zero.
	if (port.kind === 'peer' && port.ch !== null) return channelColor(port.ch);
	return NEUTRAL;
}

// A removed cable frees its slot in place; renumbering would reroute live audio.
export function deriveSlots(occupiedHandles: string[], trailing: boolean, max = Infinity, min = 0): Slot[] {
	const taken = new Set<number>();
	for (const h of occupiedHandles) {
		const ch = channelOf(h);
		if (ch !== null) taken.add(ch);
	}

	const end = Math.min(Math.max(taken.size === 0 ? 0 : Math.max(...taken), min), max);
	const slots: Slot[] = [];
	for (let ch = 1; ch <= end; ch++) {
		slots.push({ id: channelHandle(ch), ch, occupied: taken.has(ch) });
	}
	if (trailing && end < max) {
		slots.push({ id: channelHandle(end + 1), ch: end + 1, occupied: false });
	}
	return slots;
}

export function freeRunFrom(occupiedHandles: string[], start: number, count: number): number[] {
	const taken = new Set<number>();
	for (const h of occupiedHandles) {
		const ch = channelOf(h);
		if (ch !== null) taken.add(ch);
	}
	const run: number[] = [];
	for (let ch = start; run.length < count; ch++) {
		if (!taken.has(ch)) run.push(ch);
	}
	return run;
}
