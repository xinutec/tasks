import { HttpErrorResponse } from '@angular/common/http';
import { TestBed } from '@angular/core/testing';
import { Observable, Subject } from 'rxjs';
import { afterEach, describe, expect, it } from 'vitest';

import { Holder, Me, Session, Task } from './models';
import { TaskStore } from './task-store';
import { TasksApi } from './tasks-api';

function task(id: number): Task {
  return {
    id,
    subject: `task ${id}`,
    status: 'open',
    assignee: { kind: 'nobody' },
    detailed: false,
    body_lines: 0,
    created_at: '2026-08-05T09:00:00Z',
    updated_at: '2026-08-05T09:00:00Z',
  };
}

/** A store whose every request waits for the test to answer it, in any order. */
function setup() {
  const asked = {
    me: [] as Subject<Me>[],
    open: [] as Subject<Task[]>[],
    closed: [] as Subject<Task[]>[],
    holders: [] as Subject<Holder[]>[],
    sessions: [] as Subject<Session[]>[],
  };
  const pending = <T>(into: Subject<T>[]): Observable<T> => {
    const answer = new Subject<T>();
    into.push(answer);
    return answer;
  };
  const api: Pick<TasksApi, 'me' | 'list' | 'holders' | 'sessions'> = {
    me: () => pending(asked.me),
    list: (opts = {}) => pending(opts.done ? asked.closed : asked.open),
    holders: () => pending(asked.holders),
    sessions: () => pending(asked.sessions),
  };
  TestBed.configureTestingModule({ providers: [{ provide: TasksApi, useValue: api }] });
  return { store: TestBed.inject(TaskStore), asked };
}

const unreachable = () => new HttpErrorResponse({ status: 0 });

function show(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true });
  document.dispatchEvent(new Event('visibilitychange'));
}

describe('TaskStore', () => {
  afterEach(() => show('visible'));

  it('keeps the list it had when a reload fails, and says why', () => {
    const { store, asked } = setup();
    store.ensure();
    asked.open[0].next([task(1)]);
    store.refresh();
    asked.open[1].error(unreachable());

    expect(store.tasks().map((t) => t.id)).toEqual([1]);
    expect(store.arrived()).toBe(true);
    expect(store.failed()).toBe('no answer — check the VPN');
  });

  it('has nothing to draw when the first load fails', () => {
    const { store, asked } = setup();
    store.ensure();
    asked.open[0].error(unreachable());

    expect(store.arrived()).toBe(false);
    expect(store.loading()).toBe(false);
    expect(store.failed()).toBe('no answer — check the VPN');
  });

  it('withdraws the failure when a later load works', () => {
    const { store, asked } = setup();
    store.ensure();
    asked.open[0].error(unreachable());
    store.refresh();
    asked.open[1].next([task(2)]);

    expect(store.failed()).toBeNull();
    expect(store.tasks().map((t) => t.id)).toEqual([2]);
  });

  it('drops the answer to an older load that arrives after a newer one', () => {
    const { store, asked } = setup();
    store.ensure();
    store.refresh();
    asked.open[1].next([task(2)]);
    asked.open[0].next([task(1)]);
    asked.open[0].error(unreachable());

    expect(store.tasks().map((t) => t.id)).toEqual([2]);
    expect(store.failed()).toBeNull();
  });

  it('loads again when the page comes back on screen', () => {
    const { store, asked } = setup();
    store.ensure();
    show('hidden');
    expect(asked.open).toHaveLength(1);
    show('visible');
    expect(asked.open).toHaveLength(2);
    expect(store.refreshed()).toBe(2);
  });

  it('loads nothing on return before anything was asked for', () => {
    const { asked } = setup();
    show('visible');
    expect(asked.open).toHaveLength(0);
  });

  it('hands work to the sessions that have a name, in name order', () => {
    const { store, asked } = setup();
    store.ensure();
    const seen = { first_seen: '2026-08-01T09:00:00Z', last_seen: '2026-08-08T09:00:00Z', open: 0 };
    asked.sessions[0].next([
      { id: 'u-1', ...seen },
      { id: 'u-2', name: 'travel', ...seen },
      { id: 'u-3', name: '  ', ...seen },
      { id: 'u-4', name: 'health', ...seen },
    ]);

    expect(store.named()).toEqual([
      { id: 'u-4', name: 'health' },
      { id: 'u-2', name: 'travel' },
    ]);
  });
});
