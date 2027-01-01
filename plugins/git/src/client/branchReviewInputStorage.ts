import type { GitReviewFailure, GitReviewInput, GitReviewInputAction, GitReviewInputAnswer } from "@keepdeck/plugin-api";

export type ReviewInputPort = (action: GitReviewInputAction) => Promise<GitReviewInputAnswer>;
type Mutation = Exclude<GitReviewInputAction, { kind: "privateInputs" }>;
type List = Extract<GitReviewInputAnswer, { kind: "privateInputs" }>;
type ReadFailure = Extract<GitReviewInputAnswer, { ok: false }>;

/** Serialize writes with explicit Save and keep at most one waiting write
 * per editor. The host checks the checkout and the stored revision. */
export class BranchReviewInputStorage {
  private tail = Promise.resolve();
  private revision?: string;
  private conflicted = false;
  private readonly waiting = new Map<string, {
    input: () => GitReviewInput;
    refresh: boolean;
    done: Promise<GitReviewFailure | undefined>;
  }>();

  private enqueue<T>(job: () => Promise<T>) {
    const done = this.tail.then(job);
    this.tail = done.then(() => {}, () => {});
    return done;
  }

  private async send(port: ReviewInputPort, action: GitReviewInputAction): Promise<GitReviewInputAnswer> {
    try {
      return await port(action);
    } catch {
      return { ok: false, error: "unavailable" };
    }
  }

  private async list(port: ReviewInputPort): Promise<List | ReadFailure> {
    const answer = await this.send(port, { kind: "privateInputs" });
    if (!answer.ok) return answer;
    if (answer.kind !== "privateInputs") return { ok: false, error: "unavailable" };
    this.revision = answer.revision;
    this.conflicted = false;
    return answer;
  }

  read(port: ReviewInputPort) {
    return this.enqueue(() => this.list(port));
  }

  private async mutate(port: ReviewInputPort, action: (revision: string) => Mutation): Promise<GitReviewFailure | undefined> {
    if (this.conflicted) return "conflict";
    if (!this.revision) {
      const current = await this.list(port);
      if (!current.ok) return current.error;
      this.revision = current.revision;
    }
    const answer = await this.send(port, action(this.revision));
    if (!answer.ok || answer.kind !== "inputChanged") {
      this.revision = undefined;
      this.conflicted = !answer.ok && answer.error === "conflict";
      return answer.ok ? "unavailable" : answer.error;
    }
    this.revision = answer.revision;
  }

  remember(port: ReviewInputPort, id: string, input: () => GitReviewInput, refresh: boolean) {
    const waiting = this.waiting.get(id);
    if (waiting) {
      waiting.input = input;
      waiting.refresh ||= refresh;
      return waiting.done;
    }
    const done = this.enqueue(async () => {
      const current = this.waiting.get(id);
      this.waiting.delete(id);
      if (current?.refresh) {
        const answer = await this.list(port);
        if (!answer.ok) return answer.error;
      }
      return this.mutate(port, revision => ({ kind: "rememberInput", revision, input: (current?.input ?? input)() }));
    });
    this.waiting.set(id, { input, refresh, done });
    return done;
  }

  discard(port: ReviewInputPort, id: string) {
    return this.enqueue(async () => {
      if (this.conflicted) {
        const answer = await this.list(port);
        if (!answer.ok) return answer.error;
      }
      return this.mutate(port, revision => ({ kind: "discardInput", revision, id }));
    });
  }

  save<T>(job: () => Promise<T>) {
    return this.enqueue(async () => {
      try {
        return await job();
      } finally {
        // The atomic promotion also retires the old recovery revision.
        this.revision = undefined;
      }
    });
  }
}
