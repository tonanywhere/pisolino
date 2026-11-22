import { strict as assert } from "node:assert";
import { ShutdownGate, type Control, type Snapshot, ControlBuffer } from "../src/adapter/opencode_shutdown_gate";
import { LifecycleWriter } from "../src/adapter/opencode_socket_writer";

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

const snapshot = (session_id: string | null = "session", cwd = "/tmp/project"): Snapshot => ({
	version: 1,
	type: "snapshot",
	seq: 1,
	auth: "secret",
	session_id,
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
	cwd: "/tmp/project",
});

async function writerRetainsShortWriteSuffix(): Promise<void> {
	const socket = new ShortWriteSocket();
	const writer = new LifecycleWriter(async () => socket);
	assert.equal(writer.enqueue({ type: "snapshot", marker: "x".repeat(80) }), true);
	assert.equal(writer.enqueue({ type: "oversized", marker: "x".repeat(70_000) }), false);
	await writer.drain();
	const wire = new TextDecoder().decode(
		socket.chunks.reduce((all, chunk) => {
			const next = new Uint8Array(all.byteLength + chunk.byteLength);
			next.set(all);
			next.set(chunk, all.byteLength);
			return next;
		}, new Uint8Array()),
	);
	assert.deepEqual(JSON.parse(wire), { type: "snapshot", marker: "x".repeat(80) });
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
	const disconnected = Promise.withResolvers<void>();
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
		() => disconnected.resolve(),
	);
	writer.enqueue({ type: "initial", marker: "x".repeat(60_000) });
	await disconnected.promise;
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
	const partialWritten = Promise.withResolvers<void>();
	let firstEnded = false;
	let wrotePrefix = false;
	const first = {
		write(data: Uint8Array): number {
			if (!wrotePrefix) {
				wrotePrefix = true;
				partialWritten.resolve();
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
	await partialWritten.promise;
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
	await Bun.sleep(10);
	assert.equal(timerRan, true);
	assert.equal(attempts, 1);
	writer.close();
}

async function acceptedCommitWaitsForDelivery(): Promise<void> {
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => snapshot(),
		respond: async type => {
			responses.push(type);
			if (type === "accepted") return delivered.promise;
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 1);
	assert.deepEqual(responses, ["ready", "accepted"]);
}

async function acceptedCommitRejectsBusyAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered.promise : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	current = { ...current, busy: true };
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}

async function acceptedCommitRejectsLostHistoryAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: async type => {
			responses.push(type);
			return type === "accepted" ? delivered.promise : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	current = { ...current, saved_history: false };
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}

async function acceptedCommitRejectsContextChangeAfterDelivery(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const delivered = Promise.withResolvers<boolean>();
	const release = () => delivered.resolve(true);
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
			return type === "accepted" ? delivered.promise : true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	activeContext = newContext;
	release();
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "accepted", "rejected"]);
}


function controlBufferResetsAfterConnectionLoss(): void {
	const buffer = new ControlBuffer();
	assert.deepEqual(buffer.push('{"type":"prepare_shutdown"'), []);
	buffer.reset();
	assert.deepEqual(buffer.push('{"type":"cancel_shutdown"}\n'), ['{"type":"cancel_shutdown"}']);
}

function controlBufferJoinsSplitUtf8(): void {
	const buffer = new ControlBuffer();
	const line = JSON.stringify({ type: "prepare_shutdown", cwd: "/tmp/proyéct" });
	const bytes = new TextEncoder().encode(`${line}\n`);
	const split = bytes.indexOf(0xc3) + 1;
	assert.ok(split > 0 && split < bytes.length);
	assert.deepEqual(buffer.push(bytes.subarray(0, split)), []);
	assert.deepEqual(buffer.push(bytes.subarray(split)), [line]);
}

function controlBufferResetFlushesPartialUtf8(): void {
	const buffer = new ControlBuffer();
	const bytes = new TextEncoder().encode("é");
	assert.deepEqual(buffer.push(bytes.subarray(0, 1)), []);
	buffer.reset();
	const line = '{"type":"cancel_shutdown"}\n';
	assert.deepEqual(buffer.push(new TextEncoder().encode(line)), ['{"type":"cancel_shutdown"}']);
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
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	gate.handle(control("cancel_shutdown"));
	await Bun.sleep(10);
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
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = snapshot("other", "/tmp/moved");
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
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
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	connected = false;
	gate.connectionLost();
	await Bun.sleep(10);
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
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 1);
	assert.deepEqual(responses, ["ready", "accepted"]);
}

async function a_throwing_shutdown_is_reported(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const failures: unknown[][] = [];
	const context: { shutdown(): void } = {
		shutdown: () => {
			shutdowns++;
			throw new Error("boom");
		},
	};
	const originalError = console.error;
	console.error = (...args: unknown[]) => {
		failures.push(args);
	};
	try {
		const gate = new ShutdownGate({
			connected: () => true,
			context: () => context,
			observe: () => snapshot(),
			respond: (type) => {
				responses.push(type);
				return true;
			},
		});
		gate.handle(control("prepare_shutdown"));
		gate.handle(control("commit_shutdown"));
		await Bun.sleep(10);
		assert.equal(shutdowns, 1);
		assert.deepEqual(responses, ["ready", "accepted"]);
		assert.equal(failures.length, 1);
	} finally {
		console.error = originalError;
	}
}

async function nullSessionIDIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => snapshot(null),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function nullBusyIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => ({ ...snapshot(), busy: null }),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function savedHistoryFalseIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => ({ ...snapshot(), saved_history: false }),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function busyTrueIsNeverEligible(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => ({ ...snapshot(), busy: true }),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

async function a_busy_commit_after_ready_is_rejected(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = { ...current, busy: true };
	gate.handle(control("commit_shutdown"));
	assert.deepEqual(responses, ["ready", "rejected"]);
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function a_lost_history_commit_after_ready_is_rejected(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	current = { ...current, saved_history: false };
	gate.handle(control("commit_shutdown"));
	assert.deepEqual(responses, ["ready", "rejected"]);
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function a_busy_flip_before_finish_rejects_without_acceptance(): Promise<void> {
	let current = snapshot();
	let shutdowns = 0;
	const responses: string[] = [];
	const context: { shutdown(): void } = { shutdown: () => shutdowns++ };
	const gate = new ShutdownGate({
		connected: () => true,
		context: () => context,
		observe: () => current,
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	current = { ...current, busy: true };
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["ready", "rejected"]);
}

async function a_disconnected_gate_rejects_the_prepare(): Promise<void> {
	let shutdowns = 0;
	const responses: string[] = [];
	const gate = new ShutdownGate({
		connected: () => false,
		context: () => ({ shutdown: () => shutdowns++ }),
		observe: () => snapshot(),
		respond: (type) => {
			responses.push(type);
			return true;
		},
	});
	gate.handle(control("prepare_shutdown"));
	gate.handle(control("commit_shutdown"));
	await Bun.sleep(10);
	assert.equal(shutdowns, 0);
	assert.deepEqual(responses, ["rejected", "rejected"]);
}

await writerRetainsShortWriteSuffix();
await writerRewindsPartialRecordOnReconnect();
await writerQueueLimitSurvivesReconnect();
await writerAbortsPartialRecordBeforeReconnect();
await writerFailureRetryYieldsToTimers();
await acceptedCommitWaitsForDelivery();
await acceptedCommitRejectsBusyAfterDelivery();
await acceptedCommitRejectsLostHistoryAfterDelivery();
await acceptedCommitRejectsContextChangeAfterDelivery();
controlBufferResetsAfterConnectionLoss();
controlBufferJoinsSplitUtf8();
controlBufferResetFlushesPartialUtf8();
await commitCancelInOneReadDoesNotShutdown();
await identityChangeRejectsDeferredShutdown();
await connectionLossCancelsDeferredShutdown();
await acceptedCommitShutsDownAfterFinalValidation();
await a_throwing_shutdown_is_reported();
await nullSessionIDIsNeverEligible();
await nullBusyIsNeverEligible();
await savedHistoryFalseIsNeverEligible();
await busyTrueIsNeverEligible();
await a_busy_commit_after_ready_is_rejected();
await a_lost_history_commit_after_ready_is_rejected();
await a_busy_flip_before_finish_rejects_without_acceptance();
await a_disconnected_gate_rejects_the_prepare();
console.log("opencode TypeScript runtime boundary tests passed");
