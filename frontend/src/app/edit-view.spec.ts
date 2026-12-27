import { HttpErrorResponse } from '@angular/common/http';
import { ComponentFixture, TestBed } from '@angular/core/testing';
import { Subject } from 'rxjs';
import { describe, expect, it } from 'vitest';

import { EditView } from './edit-view';
import { TaskDetail } from './models';
import { TaskStore } from './task-store';
import { TasksApi } from './tasks-api';

function detail(id: number): TaskDetail {
  return {
    id,
    subject: `task ${id}`,
    status: 'open',
    assignee: { kind: 'nobody' },
    detailed: true,
    body_lines: 1,
    created_at: '2026-08-05T09:00:00Z',
    updated_at: '2026-08-05T09:00:00Z',
    body: `notes of ${id}`,
    body_html: '',
    events: [],
    restorable: false,
    text_version: 1,
  };
}

/** The form, with every answer held until the test gives it, in any order. */
function setup() {
  const asked = new Map<number, Subject<TaskDetail>>();
  const api: Pick<TasksApi, 'task'> = {
    task: (id) => {
      const answer = new Subject<TaskDetail>();
      asked.set(id, answer);
      return answer;
    },
  };
  TestBed.configureTestingModule({
    providers: [
      { provide: TasksApi, useValue: api },
      { provide: TaskStore, useValue: {} },
    ],
  });
  const fixture = TestBed.createComponent(EditView);
  go(fixture, 4);
  return { fixture, form: fixture.componentInstance, asked };
}

function go(fixture: ComponentFixture<EditView>, id: number) {
  fixture.componentRef.setInput('id', String(id));
  fixture.detectChanges();
}

describe('EditView', () => {
  it('keeps the words of the task on screen when the one before it answers last', () => {
    const { fixture, form, asked } = setup();
    go(fixture, 7);
    asked.get(7)?.next(detail(7));
    asked.get(4)?.next(detail(4));
    expect(form.opened()?.id).toBe(7);
    expect(form.body()).toBe('notes of 7');
  });

  it('says nothing of a task since left that could not be read', () => {
    const { fixture, form, asked } = setup();
    go(fixture, 7);
    asked.get(4)?.error(new HttpErrorResponse({ status: 0 }));
    expect(form.failed()).toBeNull();
    asked.get(7)?.error(new HttpErrorResponse({ status: 0 }));
    expect(form.failed()).not.toBeNull();
  });
});
