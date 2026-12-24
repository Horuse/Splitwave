import { getEnginePort } from '../../engine';
import type { MidiMessage } from '../../generated/MidiMessage';
import type { MidiBinding } from '@splitwave/nodes';

const MIDI_EVENT = 'midi://message';
/** Pedals and buttons send 0 or 127; a knob counts as on past halfway. */
const CC_ON = 64;
const NOTE_NAMES = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];

function isOn(m: MidiMessage): boolean {
	return m.kind === 'note' ? m.value > 0 : m.value >= CC_ON;
}

/** Middle C (60) is C4. */
export function formatMidi(b: MidiBinding): string {
	const control = b.kind === 'note' ? `${NOTE_NAMES[b.number % 12]}${Math.floor(b.number / 12) - 1}` : `CC ${b.number}`;
	return `${control} ch ${b.channel}`;
}

/** While `learning` is set, the next pressed note or moved CC becomes the binding. */
export function useMidiLearn(learning: () => boolean, onLearn: (b: MidiBinding) => void) {
	getEnginePort().listen<MidiMessage>(MIDI_EVENT, (m) => {
		if (learning() && isOn(m)) onLearn({ device: m.device, channel: m.channel, kind: m.kind, number: m.number });
	});
}
