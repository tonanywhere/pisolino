export type LifecycleSocket = {
	write(data: Uint8Array): number;
	end(): void;
};

type QueuedWrite = {
	data: Uint8Array;
	offset: number;
};

const MAX_RECORD_BYTES = 64 * 1024;
const CONTROL_QUEUE_LIMIT = 128 * 1024;
const RETRY_DELAY_MS = 25;

function sleep(milliseconds: number): Promise<void> {
	const { promise, resolve } = Promise.withResolvers<void>();
	setTimeout(resolve, milliseconds);
	return promise;
}

export class LifecycleWriter {
	private readonly queue: QueuedWrite[] = [];
	private readonly drainWaiters: Array<() => void> = [];
	private readonly connect: () => Promise<LifecycleSocket | undefined>;
	private readonly onConnectionError: (socket: LifecycleSocket) => void;
	private readonly onQueueOverflow: () => void;
	private queuedBytes = 0;
	private draining: Promise<void> | undefined;
	private activeSocket: LifecycleSocket | undefined;
	private closed = false;

	constructor(
		connect: () => Promise<LifecycleSocket | undefined>,
		onConnectionError: (socket: LifecycleSocket) => void = () => {},
		onQueueOverflow: () => void = () => {},
	) {
		this.connect = connect;
		this.onConnectionError = onConnectionError;
		this.onQueueOverflow = onQueueOverflow;
	}

	enqueue(record: unknown): boolean {
		if (this.closed) return false;
		const data = new TextEncoder().encode(`${JSON.stringify(record)}\n`);
		if (data.byteLength > MAX_RECORD_BYTES || this.queuedBytes + data.byteLength > CONTROL_QUEUE_LIMIT) {
			this.onQueueOverflow();
			return false;
		}
		this.queue.push({ data, offset: 0 });
		this.queuedBytes += data.byteLength;
		this.start();
		return true;
	}

	clear(): void {
		this.queue.length = 0;
		this.queuedBytes = 0;
		this.resolveDrainWaiters();
	}

	abort(): void {
		this.clear();
		const socket = this.activeSocket;
		if (socket) {
			this.activeSocket = undefined;
			this.onConnectionError(socket);
		}
	}
	close(): void {
		this.closed = true;
		this.clear();
	}

	drain(): Promise<void> {
		if (this.queue.length === 0) return Promise.resolve();
		const { promise, resolve } = Promise.withResolvers<void>();
		this.drainWaiters.push(resolve);
		this.start();
		return promise;
	}

	private resolveDrainWaiters(): void {
		while (this.drainWaiters.length > 0) this.drainWaiters.shift()?.();
	}

	private start(): void {
		if (this.closed || this.draining || this.queue.length === 0) return;
		const task = this.flush();
		this.draining = task;
		void task.then(
			() => this.finish(task),
			() => this.finish(task),
		);
	}

	private finish(task: Promise<void>): void {
		if (this.draining !== task) return;
		this.draining = undefined;
		if (this.queue.length === 0) {
			this.resolveDrainWaiters();
		} else if (!this.closed) {
			this.start();
		}
	}

	private resetOffsets(): void {
		for (const entry of this.queue) {
			this.queuedBytes += entry.offset;
			entry.offset = 0;
		}
	}

	private async flush(): Promise<void> {
		let socket: LifecycleSocket | undefined;
		try {
			try {
				socket = await this.connect();
			} catch {
				await sleep(RETRY_DELAY_MS);
				return;
			}
			if (!socket) {
				await sleep(RETRY_DELAY_MS);
				return;
			}
			this.activeSocket = socket;
			while (!this.closed && this.activeSocket === socket && this.queue.length > 0) {
				const entry = this.queue[0];
				const remaining = entry.data.subarray(entry.offset);
				let written: number;
				try {
					written = socket.write(remaining);
				} catch {
					this.resetOffsets();
					this.onConnectionError(socket);
					await sleep(RETRY_DELAY_MS);
					return;
				}
				if (!Number.isSafeInteger(written) || written < 0 || written > remaining.byteLength) {
					this.resetOffsets();
					this.onConnectionError(socket);
					await sleep(RETRY_DELAY_MS);
					return;
				}
				if (written === 0) {
					await sleep(5);
					continue;
				}
				entry.offset += written;
				this.queuedBytes -= written;
				if (entry.offset === entry.data.byteLength) this.queue.shift();
			}
		} finally {
			if (this.activeSocket === socket) this.activeSocket = undefined;
		}
	}
}
