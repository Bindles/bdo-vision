"""Validate docs/kanban.json and generate the human/agent Kanban page.

The JSON file is the single source. `--check` verifies that docs/KANBAN.md is
current without writing. No network, profile or user data is read.
"""

import argparse
from datetime import date, timedelta
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'docs' / 'kanban.json'
OUTPUT = ROOT / 'docs' / 'KANBAN.md'
COLUMNS = ('backlog', 'ready', 'in_progress', 'review', 'done', 'blocked')
PRIORITIES = ('P0', 'P1', 'P2')
EFFORTS = ('S', 'M', 'L')


def parse_date(value, label):
    try:
        return date.fromisoformat(value)
    except (TypeError, ValueError) as error:
        raise ValueError(f'{label} must be an ISO date: {value!r}') from error


def validate(board):
    if not isinstance(board, dict) or board.get('schema') != 1:
        raise ValueError('docs/kanban.json must be an object with schema 1')
    for key in ('title', 'updated', 'horizon', 'wip_limits', 'workflow', 'done', 'tasks', 'human_gates'):
        if key not in board:
            raise ValueError(f'board is missing {key}')
    updated = parse_date(board['updated'], 'updated')
    horizon = board['horizon']
    if not isinstance(horizon, dict):
        raise ValueError('horizon must be an object')
    start = parse_date(horizon.get('start'), 'horizon.start')
    end = parse_date(horizon.get('end'), 'horizon.end')
    days = horizon.get('days')
    if not isinstance(days, int) or days < 1:
        raise ValueError('horizon.days must be a positive integer')
    if (end - start).days + 1 != days:
        raise ValueError('horizon.end does not match horizon.days')
    if board['workflow'] != list(COLUMNS):
        raise ValueError(f'workflow must be {list(COLUMNS)}')
    limits = board['wip_limits']
    if not isinstance(limits, dict):
        raise ValueError('wip_limits must be an object')
    for column in ('ready', 'in_progress', 'review'):
        if not isinstance(limits.get(column), int) or limits[column] < 0:
            raise ValueError(f'wip_limits.{column} must be a non-negative integer')

    seen = set()
    done_cards = board['done']
    if not isinstance(done_cards, list) or not done_cards:
        raise ValueError('done must be a non-empty list')
    for card in done_cards:
        if not isinstance(card, dict):
            raise ValueError('every done card must be an object')
        for key in ('id', 'title', 'completed', 'stream', 'evidence'):
            if not isinstance(card.get(key), str) or not card[key].strip():
                raise ValueError(f'done card is missing {key}')
        if card['id'] in seen:
            raise ValueError(f'duplicate card id {card["id"]}')
        seen.add(card['id'])
        if parse_date(card['completed'], f'{card["id"]}.completed') > updated:
            raise ValueError(f'{card["id"]} was completed after updated')

    tasks = board['tasks']
    if not isinstance(tasks, list) or len(tasks) != days:
        raise ValueError(f'tasks must contain exactly {days} entries, one per horizon day')
    by_id = {}
    dates = set()
    for task in tasks:
        if not isinstance(task, dict):
            raise ValueError('every task must be an object')
        for key in ('id', 'title', 'date', 'stream', 'priority', 'effort', 'status', 'depends_on', 'paths', 'acceptance'):
            if key not in task:
                raise ValueError(f'task is missing {key}: {task.get("id")}')
        task_id = task['id']
        if not isinstance(task_id, str) or not task_id.strip():
            raise ValueError('task id must be a non-empty string')
        if task_id in seen:
            raise ValueError(f'duplicate card id {task_id}')
        seen.add(task_id)
        by_id[task_id] = task
        if not isinstance(task['title'], str) or not task['title'].strip():
            raise ValueError(f'{task_id} title is empty')
        day = parse_date(task['date'], f'{task_id}.date')
        if not start <= day <= end:
            raise ValueError(f'{task_id} date is outside the horizon')
        if day in dates:
            raise ValueError(f'more than one task is planned for {day}')
        dates.add(day)
        if not isinstance(task['stream'], str) or not task['stream'].strip():
            raise ValueError(f'{task_id} stream is empty')
        if task['priority'] not in PRIORITIES:
            raise ValueError(f'{task_id} priority must be one of {PRIORITIES}')
        if task['effort'] not in EFFORTS:
            raise ValueError(f'{task_id} effort must be one of {EFFORTS}')
        if task['status'] not in COLUMNS:
            raise ValueError(f'{task_id} status must be one of {COLUMNS}')
        if not isinstance(task['depends_on'], list) or any(not isinstance(dep, str) for dep in task['depends_on']):
            raise ValueError(f'{task_id} depends_on must be a list of ids')
        if task['depends_on'] != sorted(set(task['depends_on'])):
            raise ValueError(f'{task_id} depends_on must be unique and sorted')
        if not isinstance(task['paths'], list) or not task['paths'] or any(not isinstance(path, str) or not path for path in task['paths']):
            raise ValueError(f'{task_id} paths must be a non-empty list of paths')
        if not isinstance(task['acceptance'], str) or not task['acceptance'].strip():
            raise ValueError(f'{task_id} acceptance is empty')
    for task_id, task in by_id.items():
        for dependency in task['depends_on']:
            if dependency not in by_id:
                raise ValueError(f'{task_id} depends on unknown task {dependency}')
            if dependency == task_id:
                raise ValueError(f'{task_id} depends on itself')
            if parse_date(by_id[dependency]['date'], dependency) >= parse_date(task['date'], task_id):
                raise ValueError(f'{task_id} must be dated after its dependency {dependency}')

    expected_dates = {start + timedelta(days=offset) for offset in range(days)}
    if dates != expected_dates:
        raise ValueError('tasks must cover every day in the horizon exactly once')
    counts = {column: 0 for column in COLUMNS}
    for task in tasks:
        counts[task['status']] += 1
    for column in ('ready', 'in_progress', 'review'):
        if counts[column] > limits[column]:
            raise ValueError(f'{column} has {counts[column]} cards; WIP limit is {limits[column]}')
    completed_ids = {card['id'] for card in done_cards} | {task['id'] for task in tasks if task['status'] == 'done'}
    for task in tasks:
        if task['status'] in ('ready', 'in_progress', 'review'):
            missing = [dep for dep in task['depends_on'] if dep not in completed_ids]
            if missing:
                raise ValueError(f'{task["id"]} is {task["status"]} before dependencies are done: {missing}')

    gates = board['human_gates']
    if not isinstance(gates, list):
        raise ValueError('human_gates must be a list')
    for gate in gates:
        if not isinstance(gate, dict):
            raise ValueError('every human gate must be an object')
        for key in ('id', 'title', 'owner', 'blocks', 'acceptance'):
            if not isinstance(gate.get(key), str) or not gate[key].strip():
                raise ValueError(f'human gate is missing {key}')
        if gate['id'] in seen:
            raise ValueError(f'duplicate card id {gate["id"]}')
        seen.add(gate['id'])
    return start, end, counts


def cell(value):
    return str(value).replace('|', '\\|').replace('\n', ' ')


def code_list(values):
    return ', '.join(f'`{value}`' for value in values) if values else 'none'


def render(board):
    start, end, counts = validate(board)
    limits = board['wip_limits']
    tasks = sorted(board['tasks'], key=lambda task: task['date'])
    lines = [
        '# BDO Vision 2.0 Kanban · 30-day plan',
        '',
        f'Updated `{board["updated"]}`. Horizon `{start.isoformat()}` to `{end.isoformat()}` ({board["horizon"]["days"]} days).',
        'The canonical data is `docs/kanban.json` in this checkout. Rebuild this page with `python dev.py kanban`; validate it with `python dev.py kanban --check`.',
        '',
        '## How the board works',
        '',
        'This board is the short-horizon execution plan. [ACTIVE-TASKS.md](ACTIVE-TASKS.md) keeps the long evidence log, [V2-SPEC.md](V2-SPEC.md) is the release contract and [REWRITE-PLAN.md](REWRITE-PLAN.md) keeps phase history.',
        '',
        '| Column | Meaning | WIP limit |',
        '| --- | --- | --- |',
        '| `backlog` | Planned but not ready to start. | none |',
        f'| `ready` | Dependencies are done; an agent or person may claim it. | {limits["ready"]} |',
        f'| `in_progress` | Actively being worked with a clear owner. | {limits["in_progress"]} |',
        f'| `review` | Implementation and checks are done; evidence is being reviewed. | {limits["review"]} |',
        '| `done` | Merged with evidence; the acceptance text is satisfied. | none |',
        '| `blocked` | Waiting on an external gate or a decision. | none |',
        '',
        '### Rules for people',
        '',
        '- Read the human board first. Pick the earliest `ready` task that matches your time and review capacity.',
        '- Keep no more than the WIP limit in `ready`, `in_progress` and `review`. Finish or park a card before starting another.',
        '- A task is done only after its acceptance text is met and its evidence is in the repository or linked from [ACTIVE-TASKS.md](ACTIVE-TASKS.md).',
        '- Dates are planned focus days, not promises. Move a card back to `backlog` if a dependency or human gate is not ready.',
        '- Update the JSON source, run `python dev.py kanban`, and commit the JSON and generated page together.',
        '',
        '### Rules for agents',
        '',
        '1. Parse `docs/kanban.json`, or the JSON block at the end of this page. Do not edit this generated page directly.',
        '2. Claim the earliest `ready` task whose `depends_on` cards are `done`. Set its `status` to `in_progress` and regenerate. Respect all WIP limits.',
        '3. Work only within the listed `paths` unless a real dependency requires a small related edit. Keep the project contract in [the handbook](handbook/01-start.md).',
        '4. Run the smallest relevant checks while working, then the required project checks. Add evidence to the task or the appropriate evidence log.',
        '5. Move the card to `review`, then to `done` only after checks pass and the acceptance text is met. Never mark a human-only gate as done.',
        '6. Use `blocked` only when an external gate blocks progress; record the reason in the task evidence and leave the card visible.',
        '',
        '### Current status',
        '',
        '**Dated-task counts:** ' + ' · '.join(f'`{column}`: {counts[column]}' for column in COLUMNS),
        '',
        f'**Done cards (separate from the dated tasks):** {len(board["done"])}, listed under [Done](#done) below.',
        '',
        '## Human-readable board',
        '',
        '### Done',
        '',
        '| ID | Completed | Task | Stream | Evidence |',
        '| --- | --- | --- | --- | --- |',
    ]
    for card in board['done']:
        lines.append(f'| {card["id"]} | {card["completed"]} | {cell(card["title"])} | {cell(card["stream"])} | {cell(card["evidence"])} |')
    for column, heading in (('ready', 'Ready'), ('in_progress', 'In progress'), ('review', 'Review'), ('blocked', 'Blocked')):
        lines.extend(['', f'### {heading}', ''])
        cards = [task for task in tasks if task['status'] == column]
        if not cards:
            lines.append('No cards in this column.')
            continue
        lines.extend([
            '| ID | Planned | Task | Stream | Priority | Effort | Depends on |',
            '| --- | --- | --- | --- | --- | --- | --- |',
        ])
        for task in cards:
            lines.append(
                f'| {task["id"]} | {task["date"]} | {cell(task["title"])} | {task["stream"]} | {task["priority"]} | {task["effort"]} | {code_list(task["depends_on"])} |'
            )
    lines.extend([
        '',
        '### Backlog',
        '',
        '| ID | Planned | Task | Stream | Priority | Effort | Depends on |',
        '| --- | --- | --- | --- | --- | --- | --- |',
    ])
    for task in tasks:
        if task['status'] == 'backlog':
            lines.append(
                f'| {task["id"]} | {task["date"]} | {cell(task["title"])} | {task["stream"]} | {task["priority"]} | {task["effort"]} | {code_list(task["depends_on"])} |'
            )

    lines.extend(['', '## Next 30 days', ''])
    for week in range((board['horizon']['days'] + 6) // 7):
        week_start = start + timedelta(days=week * 7)
        week_end = min(end, week_start + timedelta(days=6))
        lines.extend([f'### Week {week + 1} ({week_start.isoformat()} to {week_end.isoformat()})', ''])
        week_tasks = [task for task in tasks if week_start <= parse_date(task['date'], 'date') <= week_end]
        for task in week_tasks:
            marker = 'x' if task['status'] == 'done' else ' '
            lines.append(f'- [{marker}] **{task["id"]} · {task["date"]} · {cell(task["title"])}**')
            lines.append(
                f'  - Stream `{task["stream"]}` · priority `{task["priority"]}` · effort `{task["effort"]}` · status `{task["status"]}` · depends on: {code_list(task["depends_on"])}'
            )
            lines.append(f'  - Acceptance: {cell(task["acceptance"])}')
            lines.append(f'  - Paths: {code_list(task["paths"])}')
        lines.append('')

    lines.extend([
        '## Human-only gates',
        '',
        'These gates need a person or private data. They are not agent tasks and do not block code work unless a card lists them.',
        '',
        '| ID | Gate | Owner | Blocks | Acceptance |',
        '| --- | --- | --- | --- | --- |',
    ])
    for gate in board['human_gates']:
        lines.append(
            f'| {gate["id"]} | {cell(gate["title"])} | {cell(gate["owner"])} | {cell(gate["blocks"])} | {cell(gate["acceptance"])} |'
        )

    lines.extend([
        '',
        '## Agent-readable board',
        '',
        'The JSON block below is generated from `docs/kanban.json` and contains the same board. Agents may parse this block or the canonical file. Keep both in sync by editing only `docs/kanban.json` and running `python dev.py kanban`.',
        '',
        '```json',
        json.dumps(board, indent=2, ensure_ascii=False),
        '```',
        '',
    ])
    return '\n'.join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='validate the board and fail if docs/KANBAN.md is stale')
    args = parser.parse_args()
    try:
        board = json.loads(SOURCE.read_text(encoding='utf-8'))
        rendered = render(board)
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f'Kanban error: {error}', file=sys.stderr)
        return 1
    if args.check:
        try:
            current = OUTPUT.read_text(encoding='utf-8')
        except OSError:
            current = None
        if current != rendered:
            print('Kanban error: docs/KANBAN.md is out of date; run python dev.py kanban', file=sys.stderr)
            return 1
        print(
            f'Kanban: {len(board["tasks"])} dated tasks; {len(board["done"])} done cards; '
            f'{len(board["human_gates"])} human gates; docs/KANBAN.md in sync'
        )
        return 0
    OUTPUT.write_text(rendered, encoding='utf-8', newline='\n')
    print(f'Kanban: wrote {OUTPUT.relative_to(ROOT)} with {len(board["tasks"])} dated tasks')
    return 0


if __name__ == '__main__':
    sys.exit(main())
