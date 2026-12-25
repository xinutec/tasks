import { DOCUMENT, Injectable, computed, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { filter, fromEvent } from 'rxjs';

import { reason } from './errors';
import { said } from './holder';
import { Holder, Me, Session, Task } from './models';
import { TasksApi } from './tasks-api';

/**
 * What the whole app knows, held above the views: root-provided, so going back
 * is instant rather than blank-and-refill (`DL-ANGULAR-COMPONENT-FETCHED-LIST`).
 * A failure is withdrawn by the next success (`DL-ANGULAR-ERROR-SIGNAL-STICKY`),
 * and never takes away what an earlier load drew.
 */
@Injectable({ providedIn: 'root' })
export class TaskStore {
  private api = inject(TasksApi);
  private doc = inject(DOCUMENT);

  readonly tasks = signal<Task[]>([]);
  /** Closed tasks, newest first; null until asked for, since most visits never are. */
  readonly closed = signal<Task[] | null>(null);
  readonly closedFailed = signal<string | null>(null);
  readonly sessions = signal<Session[]>([]);
  readonly holders = signal<Holder[]>([]);
  readonly me = signal<Me | null>(null);

  /** True until the first answer, either way. */
  readonly loading = signal(true);
  /** Whether the open list has ever arrived: from then on a failed load leaves it drawn. */
  readonly arrived = signal(false);
  /** Why the latest load of the open list failed. */
  readonly failed = signal<string | null>(null);
  /** Holders or sessions unreadable: unknown, not empty. */
  readonly extrasFailed = signal<string | null>(null);

  /** Counts loads, so a view holding one task of its own reloads it with the lists. */
  readonly refreshed = signal(0);

  /** Who work is handed to by name: the sessions that have one, in name order. */
  readonly named = computed(() =>
    this.sessions()
      .flatMap((session) => {
        const name = said(session.name);
        return name ? [{ id: session.id, name }] : [];
      })
      .sort((a, b) => a.name.localeCompare(b.name)),
  );

  /** The latest load; `latest` drops the answers to any older one. */
  private turn = 0;

  constructor() {
    // Back on screen: sessions change tasks while the page sits in a pocket.
    fromEvent(this.doc, 'visibilitychange')
      .pipe(
        filter(() => this.asked && this.doc.visibilityState === 'visible'),
        takeUntilDestroyed(),
      )
      .subscribe(() => this.refresh());
  }

  /** The signed-in person's id, or null when a session is driving the page. */
  personId(): string | null {
    const me = this.me();
    return me?.kind === 'person' ? me.id : null;
  }

  /** `then`, unless a newer load has started: a slow old answer would overwrite its. */
  private latest<T>(turn: number, then: (value: T) => void): (value: T) => void {
    return (value) => {
      if (turn === this.turn) then(value);
    };
  }

  /** Load everything; writes call it again so list, counts and history agree. */
  refresh(): void {
    const turn = ++this.turn;
    this.refreshed.update((count) => count + 1);
    this.extrasFailed.set(null);
    this.api.me().subscribe({
      next: this.latest(turn, (me) => this.me.set(me)),
      // dev-lint: allow-ignored-error who is signed in stands, and the list's own failure is what is shown; on a 401 the interceptor raises the sign-in wall
      error: () => {},
    });
    this.api.list().subscribe({
      next: this.latest(turn, (tasks) => {
        this.tasks.set(tasks);
        this.arrived.set(true);
        this.failed.set(null);
        this.loading.set(false);
      }),
      error: this.latest(turn, (err: unknown) => {
        this.failed.set(reason(err));
        this.loading.set(false);
      }),
    });
    if (this.closedAsked) this.loadClosed();
    this.api.holders().subscribe({
      next: this.latest(turn, (holders) => this.holders.set(holders)),
      error: this.latest(turn, (err: unknown) => this.extrasFailed.set(reason(err))),
    });
    this.api.sessions().subscribe({
      next: this.latest(turn, (sessions) => this.sessions.set(sessions)),
      error: this.latest(turn, (err: unknown) => this.extrasFailed.set(reason(err))),
    });
  }

  /** `?done=true` sends open and closed together; only the closed are kept. */
  private loadClosed(): void {
    const turn = this.turn;
    this.api.list({ done: true }).subscribe({
      next: this.latest(turn, (tasks) => {
        const closed = tasks.filter((t) => t.status === 'done' || t.status === 'dropped');
        const at = (t: Task) => t.closed_at ?? t.updated_at;
        this.closed.set(closed.sort((a, b) => at(b).localeCompare(at(a))));
        this.closedFailed.set(null);
      }),
      error: this.latest(turn, (err: unknown) => this.closedFailed.set(reason(err))),
    });
  }

  private closedAsked = false;

  /** Load the closed list once; `refresh` keeps it current after that. */
  ensureClosed(): void {
    if (this.closedAsked) return;
    this.closedAsked = true;
    this.loadClosed();
  }

  private asked = false;

  /**
   * Load once per app: a flag, not "is it empty", since an empty list is a real
   * answer.
   */
  ensure(): void {
    if (this.asked) return;
    this.asked = true;
    this.refresh();
  }
}
