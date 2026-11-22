import { strict as assert } from "node:assert";
import { ShutdownGate, type Control, type Snapshot, ControlBuffer } from "../src/adapter/pi_shutdown_gate.ts";
import { LifecycleWriter, type LifecycleSocket } from "../src/adapter/pi_socket_writer.ts";

function sleep(milliseconds: number): Promise<void> {
	const { promise, resolve } = Promise.withResolvers<void>();
	setTimeout(resolve, milliseconds);
	return promise;
}

class ShortWriteSocket {
	readonly chunks: Uint8Array[] = [];
	private first = true;

	write(data: Uint8Array): number {
		if (this.first) {
			this.first = false;
			return 0;
		}
		const count = Math.min(3, data.byteLength);
		this.chunks.push(data.slice(0, count));
		return count;
	}

	end(): void {}
}

const snapshot = (session_file = "/tmp/session.jsonl", cwd = "/tmp/project"): Snapshot => ({
	version: 1,
	type: "snapshot",
	seq: 1,
	auth: "secret",
	session_id: "session",
	session_file,
	cwd,
	saved_history: true,
	busy: false,
});

const control = (type: Control["type"]): Control => ({
	version: 1,
	type,
	request_id: "request-1",
	session_id: "session",
	seq: 1,
	auth: "secret",
	session_file: "/tmp/session.jsonl",
	cwd: "/tmp/project",
});

function collect(chunks: Uint8Array[]): string {
	return new TextDecoder().decode(
		chunks.reduce((all, chunk) => {
			const next = new Uint8Array(all.byteLength + chunk.byteLength);
			next.set(all);
			next.set(chunk, all.byteLength);
			return next;
		}, new Uint8Array()),
	);
}

async function writerRetainsShortWriteSuffix(): Promise<void> {
	const socket = new ShortWriteSocket();
	const writer = new LifecycleWriter(async () => socket);
	assert.equal(writer.enqueue({ type: "snapshot", marker: "x".repeat(80) }), true);
	assert.equal(writer.enqueue({ type: "oversized", marker: "x".repeat(70_000) }), false);
	await writer.drain();
	assert.deepEqual(JSON.parse(collect(socket.chunks)), { type: "snapshot", marker: "x".repeat(80) });
}

async function writerCountsBufferedWritesAsFull(): Promise<void> {
	const chunks: Uint8Array[] = [];
	const socket: LifecycleSocket = {
		write(data: Uint8Array): number {
			chunks.push(data.slice());
			return data.byteLength;
		},
		end(): void {},
	};
	const writer = new LifecycleWriter(async () => socket);
	assert.equal(writer.enqueue({ type: "first" }), true);
	await writer.drain();
	assert.equal(chunks.length, 1);
	assert.deepEqual(JSON.parse(collect(chunks)), { type: "first" });
	writer.close();
}

async function writerRewindsPartialRecordOnReconnect(): Promise<void> {
	let calls = 0;
	const sent: string[] = [];
	const first = {
		write(data: Uint8Array): number {
			if (++calls === 1) return 3;
			throw new Error("disconnected");
		},
		end(): void {},
	};
	const second = {
		write(data: Uint8Array): number {
			sent.push(new TextDecoder().decode(data));
			return data.byteLength;
		},
		end(): void {},
	};
	let connections = 0;
	const writer = new LifecycleWriter(async () => (++connections === 1 ? first : second));
	writer.enqueue({ type: "snapshot" });
	await writer.drain();
	assert.deepEqual(JSON.parse(sent.join("")), { type: "snapshot" });
	writer.close();
}

async function writerQueueLimitSurvivesReconnect(): Promise<void> {
	let failed!: () => void;
	const disconnected = new Promise<void>(resolve => {
		failed = resolve;
	});
	let firstWrites = 0;
	let firstWire = "";
	const first = {
		write(data: Uint8Array): number {
			if (++firstWrites === 1) {
				firstWire += new TextDecoder().decode(data.subarray(0, 60_000));
				return 60_000;
			}
			throw new Error("disconnected");
		},
		end(): void {},
	};
	const sent: string[] = [];
	const second = {
		write(data: Uint8Array): number {
			sent.push(new TextDecoder().decode(data));
			return data.byteLength;
		},
		end(): void {},
	};
	let connections = 0;
	const writer = new LifecycleWriter(
		async () => (++connections === 1 ? first : second),
		() => failed(),
	);
	writer.enqueue({ type: "initial", marker: "x".repeat(60_000) });
	await disconnected;
	const followup = { type: "followup", marker: "y".repeat(61_000) };
	assert.equal(writer.enqueue(followup), true);
	assert.equal(writer.enqueue(followup), false);
	assert.equal(writer.enqueue(followup), false);
	await writer.drain();
	assert.ok(firstWire.length > 0);
	const records = sent.join("").trim().split("\n").map(line => JSON.parse(line));
	assert.deepEqual(records.map(record => record.type), ["initial", "followup"]);
	writer.close();
}

async function writerAbortsPartialRecordBeforeReconnect(): Promise<void> {
	let partial!: () => void;
	const partialWritten = new Promise<void>(resolve => {
		partial = resolve;
	});
	let firstEnded = false;
	let wrotePrefix = false;
	const first = {
		write(data: Uint8Array): number {
			if (!wrotePrefix) {
				wrotePrefix = true;
				partial();
				return Math.min(4, data.byteLength);
			}
			return firstEnded ? data.byteLength : 0;
		},
		end(): void {
			firstEnded = true;
		},
	};
	let next = "";
	const second = {
		write(data: Uint8Array): number {
			next += new TextDecoder().decode(data);
			return data.byteLength;
		},
		end(): void {},
	};
	let connections = 0;
	const writer = new LifecycleWriter(
		async () => (++connections === 1 ? first : second),
		socket => socket.end(),
	);
	writer.enqueue({ type: "partial", marker: "x".repeat(80) });
	await partialWritten;
	writer.abort();
	assert.equal(firstEnded, true);
	writer.enqueue({ type: "next" });
	await writer.drain();
	assert.deepEqual(JSON.parse(next), { type: "next" });
	writer.close();
}

async function writerFailureRetryYieldsToTimers(): Promise<void> {
	let attempts = 0;
	let timerRan = false;
	const writer = new LifecycleWriter(async () => {
		attempts++;
		return undefined;
	});
	setTimeout(() => {
		timerRan = true;
	}, 0);
	writer.enqueue({ type: "snapshot" });
	await sleep(10);
	assert.equal(timerRan, true);
	assert.equal(attempts, 1);
	writer.close();
}

async function acceptedCommitWaitsForDelivery(): Promise<void> {
	let shutdowns = 0;
	let release!: () => void;
	const delivered = new Promise<boolean>(resolve => {
		release = () => resolve(true);
	});
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => snapshot(),
		respond: async type => {
			responses.push(type);
			if (type === "accepted") return delivered;
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await sleep(10);
	assert.equal(shutdowns, 0);
	release();
	await sleep(10);
	assert.equal(shutdowns, 1);
	assert.deepEqual(responses, ["ready", "accepted"]);
}

async function acceptedCommitRejectsBusyAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	let release!: () => void;
	const delivered = new Promise<boolean>(resolve => {
		release = () => resolve(true);
	});
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await sleep(10);
	current = { ...current, busy: true };
	release();
	await sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}

async function acceptedCommitRejectsContextChangeAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	let release!: () => void;
	const delivered = new Promise<boolean>(resolve => {
		release = () => resolve(true);
	});
	const responses: string[] = [];
	const oldContext: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const newContext: { shutdown(): void } = { shutdown: () => shutdowns++ };
	let activeContext = oldContext;
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => activeContext,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await sleep(10);
	activeContext = newContext;
	release();
	await sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}

async function ineligibleSnapshotsAreRejected(): Promise<void> {
	let current = snapshot();
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => {} }),
		observe: () => current,
		respond: type => {
			responses.push(type);
			return true;
		},
	});
	for (const patch of [
		{ saved_history: false },
		{ busy: null },
		{ busy: true },
		{ session_id: "other" },
		{ session_file: null },
		{ session_file: "/tmp/other.jsonl" },
		{ cwd: "/tmp/other" },
	]) {
		current = { ...snapshot(), ...patch };
		responses.length = 0;
		gate.handle(control("prepare_shutdown"));
		assert.deepEqual(responses, ["rejected"], JSON.stringify(patch));
		gate.connectionLost();
	}

	current = { ...snapshot(), session_file: null };
	responses.length = 0;
	gate.handle({ ...control("prepare_shutdown"), session_file: null });
	assert.deepEqual(responses, ["rejected"]);
	gate.connectionLost();

	const disconnectedResponses: string[] = [];
	const disconnected = new ShutdownGate({
		connected: () => false,
		context: () => ({ shutdown: () => {} }),
		observe: () => snapshot(),
		respond: type => {
			disconnectedResponses.push(type);
			return true;
		},
	});
	disconnected.handle(control("prepare_shutdown"));
	assert.deepEqual(disconnectedResponses, ["rejected"]);
}

function controlBufferResetsAfterConnectionLoss(): void {
	const buffer = new ControlBuffer();
	assert.deepEqual(buffer.push('{"type":"prepare_shutdown"'), []);
	buffer.reset();
	assert.deepEqual(buffer.push('{"type":"cancel_shutdown"}\n'), ['{"type":"cancel_shutdown"}']);
}

async function commitRejectionsDoNotShutdown(): Promise<void> {
	for (const scenario of ["disconnected", "unknown-request", "no-context"] as const) {
		let connected = true;
		let shutdowns = 0;
		let activeContext: { shutdown(): void } | undefined = {
			shutdown: () => shutdowns++,
		};
		const responses: string[] = [];
		const gate = new ShutdownGate({
			connected: () => connected,
			context: () => activeContext,
			observe: () => snapshot(),
			respond: type => {
				responses.push(type);
				return true;
			},
		});
		gate.handle(control("prepare_shutdown"));
		responses.length = 0;
		if (scenario === "disconnected") connected = false;
		if (scenario === "no-context") activeContext = undefined;
		const request = control("commit_shutdown");
		if (scenario === "unknown-request") request.request_id = "other";
		gate.handle(request);
		assert.deepEqual(responses, ["rejected"], scenario);
		await sleep(10);
		assert.equal(shutdowns, 0, scenario);
		assert.deepEqual(responses, ["rejected"], scenario);
	}
}

async function commitCancelInOneReadDoesNotShutdown(): Promise<void> {
	let current = snapshot();
	let connected = true;
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => connected,
		context: () => context,
		observe: () => current,
		respond: type => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	gate.handle(control("cancel_shutdown"));
	await sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready"]);
}

async function identityChangeRejectsDeferredShutdown(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => current,
		respond: type => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = snapshot("/tmp/moved.jsonl", "/tmp/moved");
	gate.handle(control("commit_shutdown"));
	await sleep(10);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function connectionLossCancelsDeferredShutdown(): Promise<void> {
	let connected = true;
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => connected,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => snapshot(),
		respond: type => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	connected = false;
	gate.connectionLost();
	await sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready"]);
}

async function acceptedCommitShutsDownAfterFinalValidation(): Promise<void> {
	let shutdowns = 0;
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => snapshot(),
		respond: type => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await sleep(10);
	assert.equal(shutdowns, 1);
	assert.deepEqual(responses, ["ready", "accepted"]);
}

await writerRetainsShortWriteSuffix();
await writerCountsBufferedWritesAsFull();
await writerRewindsPartialRecordOnReconnect();
await writerQueueLimitSurvivesReconnect();
await writerAbortsPartialRecordBeforeReconnect();
await writerFailureRetryYieldsToTimers();
await acceptedCommitWaitsForDelivery();
await acceptedCommitRejectsBusyAfterDelivery();
await acceptedCommitRejectsContextChangeAfterDelivery();
await ineligibleSnapshotsAreRejected();
controlBufferResetsAfterConnectionLoss();
await commitRejectionsDoNotShutdown();
await commitCancelInOneReadDoesNotShutdown();
await identityChangeRejectsDeferredShutdown();
await connectionLossCancelsDeferredShutdown();
await acceptedCommitShutsDownAfterFinalValidation();
console.log("pi TypeScript runtime boundary tests passed");
