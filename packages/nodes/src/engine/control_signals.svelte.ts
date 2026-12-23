import { SvelteMap } from 'svelte/reactivity';
import { parsePort } from '../ui/utils/handles';

/** `[node, port, level]`, as the engine reports it. */
export type Signal = [node: string, port: string, level: number];

/** Control signals as they stand, for lighting sockets and cables. */
export interface ControlState {
	/** 0 to 1; 0 while the pipeline is stopped. */
	level(nodeId: string, handle: string): number;
	isHigh(nodeId: string, handle: string): boolean;
	/** Why a Key Input's shortcut could not be claimed. */
	hotkeyError(nodeId: string): string;
}

export class ControlSignals implements ControlState {
	private levels = new SvelteMap<string, number>();
	private hotkeyErrors = new SvelteMap<string, string>();

	level(nodeId: string, handle: string): number {
		const port = parsePort(handle);
		return port?.signal === 'control' ? (this.levels.get(`${nodeId}|${port.name}`) ?? 0) : 0;
	}

	isHigh(nodeId: string, handle: string): boolean {
		return this.level(nodeId, handle) >= 0.5;
	}

	hotkeyError(nodeId: string): string {
		return this.hotkeyErrors.get(nodeId) ?? '';
	}

	set(signals: Signal[]): void {
		for (const [node, port, level] of signals) this.levels.set(`${node}|${port}`, level);
	}

	setHotkeyErrors(errors: Record<string, string | undefined>): void {
		this.hotkeyErrors.clear();
		for (const [node, error] of Object.entries(errors)) if (error) this.hotkeyErrors.set(node, error);
	}

	clear(): void {
		this.levels.clear();
		this.hotkeyErrors.clear();
	}
}
