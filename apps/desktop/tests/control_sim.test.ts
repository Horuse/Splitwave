import { describe, expect, it } from 'bun:test';
import cases from '../../../packages/nodes/fixtures/control.json';
import { ControlSim, type SimAction, type SimCable, type SimEvent } from '../../../packages/nodes/src/engine/control_sim';
import { patchNodes } from '../src/lib/modules/control/patches';

function describeAction(a: SimAction): unknown[] {
	if (a.kind === 'state') return [a.node, a.patch];
	return a.kind === 'file' ? [a.node, a.action] : ['cue', a.muted];
}

function eventOf(step: Record<string, any>): SimEvent | null {
	if (step.key) return { kind: 'hotkey', key: step.key[0], pressed: step.key[1] };
	if (step.midi) return { kind: 'midi', message: step.midi };
	if (step.level) return { kind: 'level', node: step.level[0], peak: step.level[1] };
	return null;
}

describe('control simulator answers the engine fixtures', () => {
	for (const c of cases as { name: string; nodes: any[]; cables: SimCable[]; steps: Record<string, any>[] }[]) {
		it(c.name, () => {
			const sim = new ControlSim();
			let pending = sim.apply(c.nodes, c.cables, 0).actions;
			for (const step of c.steps) {
				const event = eventOf(step);
				const out = event ? sim.handle(event, step.at) : sim.advance(step.at);
				expect([...pending, ...out.actions].map(describeAction)).toEqual(step.actions ?? []);
				pending = [];
				for (const [key, want] of Object.entries(step.signals ?? {})) {
					const [node, port] = key.split('.');
					expect(sim.level(node, port)).toBe(want as number);
				}
			}
		});
	}
});

describe('patchNodes', () => {
	const nodes = [{ id: 'a', data: { on: false } }];
	it('keeps the array when nothing changes', () => expect(patchNodes(nodes, [['a', { on: false }]])).toBe(nodes));
	it('applies the newest value', () =>
		expect(
			patchNodes(nodes, [
				['a', { on: false }],
				['a', { on: true }]
			])
		).toEqual([{ id: 'a', data: { on: true } }]));
});
