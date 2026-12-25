import { Routes } from '@angular/router';

import { EditView } from './edit-view';
import { ListView } from './list-view';
import { NewView } from './new-view';
import { TaskView } from './task-view';
import { WhoView } from './who-view';

/**
 * Routes for the SPA — a real table (fleet convention):
 *
 *   /            → the open list, or the closed one with ?done=1; searched by ?q=
 *                  and filtered by holder: the reader's own, or
 *                  ?who=all|sessions|pile, or ?who=session:<id> /
 *                  ?who=person:<id> for exactly one
 *   /t/:id       → one task: its prose, its status, who holds it, its history
 *   /t/:id/edit  → its title, deadline and notes, as a form
 *   /new         → file one
 *   /who         → who holds what: open/total per session, per person, and the pile
 */
export const routes: Routes = [
  { path: '', component: ListView },
  {
    path: 't/:id',
    component: TaskView,
    // A task is reached from the list however it was filtered, and from other tasks.
    data: { up: { path: '/', label: 'the list', opener: true } },
  },
  {
    path: 't/:id/edit',
    component: EditView,
    data: { up: { path: '/t/:id', label: 'the task' } },
  },
  { path: 'new', component: NewView, data: { up: { path: '/', label: 'the list' } } },
  { path: 'who', component: WhoView, data: { up: { path: '/', label: 'the list' } } },
  { path: '**', redirectTo: '' },
];
