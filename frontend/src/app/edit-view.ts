import { Location } from '@angular/common';
import { Component, computed, effect, inject, input, signal, untracked } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { scaffoldTitle } from '@xinutec/ui-scaffold';

import { reason } from './errors';
import { Change, TaskDetail } from './models';
import { MAX_SUBJECT, oneLine } from './subject';
import { TaskStore } from './task-store';
import { TasksApi } from './tasks-api';

/**
 * A task's title, deadline and notes, as a form. Status, rank and holder are
 * one tap each on the task itself, and are not repeated here.
 */
@Component({
  selector: 'app-edit-view',
  templateUrl: './edit-view.html',
  styleUrl: './task-form.scss',
  imports: [
    FormsModule,
    MatButtonModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
  ],
})
export class EditView {
  readonly id = input.required<string>();
  readonly maxSubject = MAX_SUBJECT;
  readonly oneLine = oneLine;

  private api = inject(TasksApi);
  private store = inject(TaskStore);
  private location = inject(Location);

  /** The task as it was read, which the edit is made from. */
  readonly opened = signal<TaskDetail | null>(null);
  readonly subject = signal('');
  /** `YYYY-MM-DD`, or empty for no deadline: a date input's own value. */
  readonly due = signal('');
  readonly body = signal('');
  readonly saving = signal(false);
  readonly failed = signal<string | null>(null);
  readonly loading = computed(() => this.opened() === null && this.failed() === null);

  /** What differs from the task as read: the change to send. */
  private readonly edits = computed((): Change => {
    const was = this.opened();
    if (!was) return {};
    const change: Change = {};
    const subject = this.subject().trim();
    if (subject !== was.subject) change.subject = subject;
    if (this.body() !== was.body) {
      change.body = this.body();
      // Whoever cut it down did so with all of it in view.
      change.replace_body = true;
    }
    if (this.due() !== (was.due ?? '')) {
      if (this.due()) change.due = this.due();
      else change.clear_due = true;
    }
    // Only with words: a date alone overwrites nobody's.
    if (change.subject !== undefined || change.body !== undefined) {
      change.text_version = was.text_version;
    }
    return change;
  });
  readonly dirty = computed(() => Object.keys(this.edits()).length > 0);

  constructor() {
    scaffoldTitle(() => `Edit #${this.id()}`);
    // An effect, not `ngOnInit`: the router reuses this component from one id to the next.
    effect(() => {
      const id = Number(this.id());
      untracked(() => this.read(id));
    });
  }

  private read(id: number): void {
    this.opened.set(null);
    this.failed.set(null);
    this.api.task(id).subscribe({
      next: (task) => {
        // An answer for a task since left would fill the form with another's words.
        if (Number(this.id()) !== id) return;
        this.opened.set(task);
        this.subject.set(task.subject);
        this.due.set(task.due ?? '');
        this.body.set(task.body);
      },
      error: (err: unknown) => {
        if (Number(this.id()) === id) this.failed.set(reason(err));
      },
    });
  }

  save(): void {
    const was = this.opened();
    if (!was || !this.dirty() || !this.subject().trim() || this.saving()) return;
    this.saving.set(true);
    this.failed.set(null);
    this.api.change(was.id, this.edits()).subscribe({
      next: () => {
        this.store.refresh();
        this.leave();
      },
      // The form stays as typed: a refusal must not cost the words.
      error: (err: unknown) => {
        this.saving.set(false);
        this.failed.set(reason(err));
      },
    });
  }

  /** Back to the task, which the bar's arrow also does: it is beneath this screen. */
  leave(): void {
    this.location.back();
  }
}
