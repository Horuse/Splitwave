import { modalManager, type ModalParams } from '$lib/modules/overlay/modal';
import { methods } from './methods';
import PluginPickerModal from './ui/plugin_picker_modal.svelte';
import type { PluginDescriptor } from './types';

/**
 * The installed plugins, shared by every plugin node so a graph with many of
 * them scans once rather than once per node. The backend answers unchanged
 * bundles from its on-disk cache, so a refresh only pays for what changed.
 */
class PluginCatalog {
	plugins = $state<PluginDescriptor[]>([]);
	scanning = $state(false);
	/** At least one scan has succeeded, so `plugins` reflects what is installed. */
	scanned = $state(false);
	/** Why the last scan failed; the list then still holds the scan before it. */
	error = $state<string | null>(null);
	#pending: Promise<void> | null = null;
	#pendingFull = false;

	/** Picks up plugins added, changed or removed since the last scan. */
	refresh(): Promise<void> {
		return this.#scan(false);
	}

	/** Scans once per session, for a node that must know whether its plugin is installed. */
	ensure(): Promise<void> {
		return this.scanned ? Promise.resolve() : this.#scan(false);
	}

	/** Reopens every bundle, including ones that failed to load before. */
	rescan(): Promise<void> {
		return this.#scan(true);
	}

	/** Asks the user for a plugin; undefined when they dismiss the window. */
	pick(current: string | null): Promise<string | undefined> {
		return modalManager.open<string, ModalParams & { catalog: PluginCatalog; current: string | null }>('Choose a plugin', PluginPickerModal, {
			size: 'lg',
			catalog: this,
			current
		});
	}

	#scan(full: boolean): Promise<void> {
		// A scan in flight answers anything it covers. A refresh does not cover a
		// rescan, which must reopen bundles the refresh trusted to the cache.
		if (this.#pending) {
			if (!full || this.#pendingFull) return this.#pending;
			return this.#pending.then(() => this.#scan(true));
		}
		this.scanning = true;
		this.#pendingFull = full;
		this.#pending = methods
			.scanPlugins(full)
			.then((found) => {
				this.plugins = found;
				this.scanned = true;
				this.error = null;
			})
			.catch((e: unknown) => {
				this.error = String(e);
			})
			.finally(() => {
				this.scanning = false;
				this.#pending = null;
			});
		return this.#pending;
	}
}

export const pluginCatalog = new PluginCatalog();
