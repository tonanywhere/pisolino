export type Snapshot = {
	version: 1;
	type: "snapshot";
	seq: number;
	auth: string;
	session_id: string;
	session_file: string | null;
	cwd: string;
	saved_history: boolean;
	busy: boolean | null;
	queued_messages: number | null;
	running_jobs: number | null;
	running_subagents: number | null;
	pending_deliveries: number | null;
};

export type Control = {
	version: 1;
	type: "prepare_shutdown" | "cancel_shutdown" | "commit_shutdown";
	request_id: string;
	session_id: string;
	seq: number;
	auth: string;
	session_file: string | null;
	cwd: string;
};

export class ControlBuffer {
	private value = "";

	push(data: Uint8Array | string): string[] {
		this.value += typeof data === "string" ? data : new TextDecoder().decode(data);
		const lines: string[] = [];
		while (true) {
			const end = this.value.indexOf("\n");
			if (end < 0) return lines;
			lines.push(this.value.slice(0, end).replace(/\r$/, ""));
			this.value = this.value.slice(end + 1);
		}
	}

	byteLength(): number {
		return Buffer.byteLength(this.value);
	}

	reset(): void {
		this.value = "";
	}
}

type ShutdownContext = {
	shutdown(): void | Promise<void>;
};

type GateCallbacks = {
	connected: () => boolean;
	context: () => ShutdownContext | undefined;
	observe: () => Snapshot | undefined;
	respond: (
		type: "ready" | "rejected" | "accepted",
		request: Control,
		snapshot: Snapshot | undefined,
	) => boolean | Promise<boolean>;
};

type DeferredShutdown = {
	request: Control;
	context: ShutdownContext;
	timer: ReturnType<typeof setTimeout>;
};

function sameIdentity(left: Pick<Control, "session_id" | "session_file" | "cwd">, right: Pick<Control, "session_id" | "session_file" | "cwd">): boolean {
	return left.session_id === right.session_id && left.session_file === right.session_file && left.cwd === right.cwd;
}

function eligible(snapshot: Snapshot | undefined, request: Control): boolean {
	return (
		snapshot !== undefined &&
		sameIdentity(snapshot, request) &&
		snapshot.saved_history &&
		snapshot.busy === false &&
		snapshot.queued_messages === 0 &&
		snapshot.running_jobs === 0 &&
		snapshot.running_subagents === 0 &&
		snapshot.pending_deliveries === 0
	);
}

export class ShutdownGate {
	private prepared: Control | undefined;
	private deferred: DeferredShutdown | undefined;

	constructor(private readonly callbacks: GateCallbacks) {}

	handle(request: Control): void {
		if (request.type === "prepare_shutdown") {
			this.cancelDeferred();
			this.prepared = undefined;
			const snapshot = this.callbacks.observe();
			if (this.callbacks.connected() && eligible(snapshot, request)) {
				this.prepared = request;
				this.callbacks.respond("ready", request, snapshot);
			} else {
				this.callbacks.respond("rejected", request, snapshot);
			}
			return;
		}

		if (request.type === "cancel_shutdown") {
			if (this.prepared?.request_id === request.request_id) this.prepared = undefined;
			if (this.deferred?.request.request_id === request.request_id) this.cancelDeferred();
			return;
		}

		if (request.type !== "commit_shutdown") return;
		const prepared = this.prepared;
		if (
			prepared === undefined ||
			prepared.request_id !== request.request_id ||
			!sameIdentity(prepared, request) ||
			!this.callbacks.connected()
		) {
			this.prepared = undefined;
			this.callbacks.respond("rejected", request, this.callbacks.observe());
			return;
		}
		const snapshot = this.callbacks.observe();
		const context = this.callbacks.context();
		if (context === undefined || !eligible(snapshot, request)) {
			this.prepared = undefined;
			this.callbacks.respond("rejected", request, snapshot);
			return;
		}
		let deferred: DeferredShutdown;
		deferred = {
			request,
			context,
			timer: setTimeout(() => void this.finish(deferred), 0),
		};
		this.deferred = deferred;
	}

	connectionLost(): void {
		this.cancelDeferred();
		this.prepared = undefined;
	}

	private cancelDeferred(): void {
		if (this.deferred) clearTimeout(this.deferred.timer);
		this.deferred = undefined;
	}

	private async finish(deferred: DeferredShutdown): Promise<void> {
		if (this.deferred !== deferred || this.prepared?.request_id !== deferred.request.request_id) return;
		if (!this.callbacks.connected()) {
			this.connectionLost();
			return;
		}
		const snapshot = this.callbacks.observe();
		const context = this.callbacks.context();
		if (context === undefined || !eligible(snapshot, deferred.request)) {
			this.cancelDeferred();
			this.prepared = undefined;
			void this.callbacks.respond("rejected", deferred.request, snapshot);
			return;
		}
		const delivered = await this.callbacks.respond("accepted", deferred.request, snapshot);
		if (this.deferred !== deferred || this.prepared?.request_id !== deferred.request.request_id) return;
		this.cancelDeferred();
		this.prepared = undefined;
		const currentSnapshot = this.callbacks.observe();
		const currentContext = this.callbacks.context();
		if (
			delivered &&
			this.callbacks.connected() &&
			currentContext === context &&
			eligible(currentSnapshot, deferred.request)
		) {
			void context.shutdown();
		} else if (delivered) {
			void this.callbacks.respond("rejected", deferred.request, currentSnapshot);
		}
	}
}
