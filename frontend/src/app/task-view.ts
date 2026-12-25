import { DatePipe } from '@angular/common';
import { Component, computed, effect, inject, input, signal, untracked } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleGroup, MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatCardModule } from '@angular/material/card';
import { FormsModule } from '@angular/forms';
import { MatChipsModule } from '@angular/material/chips';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatMenuModule } from '@angular/material/menu';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { ScaffoldActions, scaffoldTitle } from '@xinutec/ui-scaffold';
import { switchMap } from 'rxjs';

import { reason } from './errors';
import { PRIORITIES, PRIORITY_GLOSS, STATUS_ICON, STATUS_LABEL, holderLabel } from './holder';
import { Assignee, Change, Closed, Priority, Revision, Status, TaskDetail } from './models';
import { Rank } from './rank';
import { TaskStore } from './task-store';
import { TasksApi } from './tasks-api';

/** History entries drawn before the older ones are asked for. */
const RECENT = 5;

/**
 * One task: what it is, who has it, and its history. The move control is why
 * the screen exists, so it is one tap from the top; its words are edited on a
 * screen of their own (`EditView`).
 */
@Component({
  selector: 'app-task-view',
  templateUrl: './task-view.html',
  styleUrl: './task-view.scss',
  imports: [
    DatePipe,
    FormsModule,
    MatButtonModule,
    MatButtonToggleModule,
    MatCardModule,
    MatChipsModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatMenuModule,
    MatProgressBarModule,
    Rank,
    RouterLink,
    ScaffoldActions,
  ],
  // On the host, since the notes are drawn from HTML and have no template to bind in.
  host: { '(click)': 'follow($event)' },
})
export class TaskView {
  /** From the route (`withComponentInputBinding`), so the URL says which task is open. */
  readonly id = input.required<string>();

  private api = inject(TasksApi);
  private router = inject(Router);
  private store = inject(TaskStore);
  readonly extrasFailed = this.store.extrasFailed;

  readonly statusIcon = STATUS_ICON;
  readonly statusLabel = STATUS_LABEL;
  /** The progression as buttons; `dropped` is the other way out, in the overflow menu. */
  readonly statuses: Status[] = ['open', 'doing', 'done'];
  readonly priorities = PRIORITIES;
  readonly priorityGloss = PRIORITY_GLOSS;

  readonly task = signal<TaskDetail | null>(null);
  /** Who it can be handed to by name. */
  readonly handover = this.store.named;
  readonly loading = signal(true);
  readonly failed = signal<string | null>(null);
  /** Newest first: what happened last is what a reader comes for. */
  readonly history = computed(() => {
    const events = [...(this.task()?.events ?? [])].reverse();
    return this.wholeHistory() ? events : events.slice(0, RECENT);
  });
  readonly wholeHistory = signal(false);
  /** A write in flight: controls go inert rather than hiding, so the page doesn't jump. */
  readonly saving = signal(false);
  /** The signed-in person's id, so "give it to me" names them. */
  readonly me = computed(() => this.store.personId());

  /**
   * The version the last edit replaced, fetched on a tap, never on load: it is a
   * whole second body, and `TaskDetail.restorable` decides whether to offer it.
   */
  readonly previous = signal<Revision | null>(null);
  readonly peeking = signal(false);

  /**
   * Closed tasks the filing names that its filer just closed (`tasks::lifecycle`),
   * passed in navigation state, keyed by task so they don't follow a link away.
   */
  readonly continues = signal<{ task: number; closed: Closed[] } | null>(null);

  /** When a close here found the text unrewritten, keyed like `continues`. */
  readonly unwritten = signal<{ task: number; at: string } | null>(null);
  /** What came of it, typed into that note: it goes above the notes. */
  readonly outcome = signal('');
  readonly outcomeAsked = computed(() =>
    this.task()?.status === 'dropped' ? 'Why was it dropped?' : 'What came of it?',
  );

  constructor() {
    // The bar shows the number; the subject is the headline.
    scaffoldTitle(() => `#${this.id()}`);
    const handed = this.router.currentNavigation()?.extras.state as
      { filed?: number; closed?: Closed[] } | undefined;
    if (handed?.filed !== undefined && handed.closed?.length) {
      this.continues.set({ task: handed.filed, closed: handed.closed });
    }
    // An effect, not `ngOnInit`: the router reuses this component across `#4` → `#7`.
    // It reads the task again whenever the lists are read, so the two agree.
    effect(() => {
      const id = Number(this.id());
      this.store.refreshed();
      untracked(() => this.open(id));
    });
    this.store.ensure();
  }

  private open(id: number): void {
    // Cleared, or #7 would open showing #4, and stay on it if #7 can't be read.
    if (this.task()?.id !== id) {
      this.task.set(null);
      this.previous.set(null);
      this.outcome.set('');
      this.wholeHistory.set(false);
      this.failed.set(null);
      this.loading.set(true);
    }
    this.load(id);
  }

  /** A task named in the notes opens in the app; followed as a link, it would start the app over. */
  follow(event: MouseEvent): void {
    const link = event.target instanceof Element ? event.target.closest('.md-content a') : null;
    const id = /^\/t\/(\d+)$/.exec(link?.getAttribute('href') ?? '')?.[1];
    if (id === undefined) return;
    event.preventDefault();
    void this.router.navigate(['/t', id]);
  }

  /**
   * Show what putting it back would restore. Two taps, the first only reading:
   * undo overwrites the page, and the content answers what a reader asks better
   * than "are you sure?".
   */
  peek(): void {
    const task = this.task();
    if (!task || this.peeking()) return;
    this.peeking.set(true);
    this.api.previous(task.id).subscribe({
      next: (was) => {
        this.previous.set(was);
        this.peeking.set(false);
      },
      error: (err: unknown) => {
        this.peeking.set(false);
        this.failed.set(reason(err));
      },
    });
  }

  /** Put both columns back, as an ordinary, undoable edit. */
  restore(): void {
    const was = this.previous();
    if (!was) return;
    this.previous.set(null);
    this.change({ subject: was.subject, body: was.body, replace_body: true });
  }

  /** Close the panel without restoring. */
  dismiss(): void {
    this.previous.set(null);
  }

  /** Hand it to the person; hidden when a session drives the page. */
  moveToMe(): void {
    const me = this.me();
    if (me) this.moveTo({ kind: 'person', id: me });
  }

  private load(id: number): void {
    this.api.task(id).subscribe({
      next: (task) => {
        // An answer for a task since left would draw it under another's number.
        if (Number(this.id()) !== id) return;
        this.task.set(task);
        // Withdrawn on success: an error signal that is only ever set stays on
        // screen after the retry that fixed it (`DL-ANGULAR-ERROR-SIGNAL-STICKY`).
        this.failed.set(null);
        this.loading.set(false);
      },
      error: (err: unknown) => {
        if (Number(this.id()) !== id) return;
        this.failed.set(reason(err));
        this.loading.set(false);
      },
    });
  }

  /** Put what came of it above the notes of the task just closed. */
  addOutcome(): void {
    const outcome = this.outcome().trim();
    if (!outcome) return;
    this.change({ prepend: outcome }, undefined, () => this.outcome.set(''));
  }

  holder(assignee: Assignee): string {
    return holderLabel(assignee);
  }

  /** The control keeps what was tapped, so a refusal has to put it back. */
  setStatus(status: Status, control: MatButtonToggleGroup): void {
    this.change({ status }, () => (control.value = this.task()?.status));
  }

  /** No "unranked" item, as in the CLI: rank again to correct. */
  setPriority(priority: Priority): void {
    this.change({ priority });
  }

  /** Close it without doing it; tapping `open` undoes it. */
  drop(): void {
    this.change({ status: 'dropped' });
  }

  /**
   * The remedy for a filing that continues a closed task, in one tap: reopen that,
   * drop this, go there. Reopen first, so a failure drops nothing.
   */
  continueIn(closed: number): void {
    const task = this.task();
    if (!task || this.saving()) return;
    this.saving.set(true);
    this.api
      .change(closed, { status: 'open' })
      .pipe(switchMap(() => this.api.change(task.id, { status: 'dropped' })))
      .subscribe({
        next: () => {
          this.saving.set(false);
          this.continues.set(null);
          this.store.refresh();
          void this.router.navigate(['/t', closed]);
        },
        error: (err: unknown) => {
          this.saving.set(false);
          this.failed.set(reason(err));
        },
      });
  }

  moveTo(assignee: Assignee): void {
    this.change({ assignee });
  }

  private change(change: Change, refused?: () => void, done?: () => void): void {
    const task = this.task();
    if (!task || this.saving()) return;
    this.saving.set(true);
    this.api.change(task.id, change).subscribe({
      next: (updated) => {
        this.saving.set(false);
        this.unwritten.set(updated.unwritten ? { task: task.id, at: updated.unwritten } : null);
        done?.();
        // The lists are stale, and this task is re-read with them (the effect above),
        // not patched: the write also added to its history. `load` clears the failure.
        this.store.refresh();
      },
      error: (err: unknown) => {
        this.saving.set(false);
        this.failed.set(reason(err));
        refused?.();
      },
    });
  }
}
