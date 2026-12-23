import { ControlSignals } from '@splitwave/nodes/engine';

export const controlStore = {
	/** Filled only while the open editor shows the running pipeline. */
	signals: new ControlSignals(),
	/** The engine's last settings change this window has taken in. A graph sent
	 * with it tells the engine whether its values are the user's or just old. */
	revision: 0
};
