import { Component, input } from '@angular/core';

import { Task } from './models';

/**
 * A task's rank, drawn alike on every screen: the raised one when a deadline is
 * near, else the one somebody set, and nothing for neither, since absence is not
 * a level. The rule lives in SQL.
 */
@Component({
  selector: 'app-rank',
  templateUrl: './rank.html',
  styleUrl: './rank.scss',
})
export class Rank {
  readonly task = input.required<Pick<Task, 'priority' | 'escalated_to'>>();
}
