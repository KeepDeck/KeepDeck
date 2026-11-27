// Written by the tasks crate's test `the_feed_s_examples_are_written_beside_the_exported_types`. Do not edit.

import type { Published } from "./Published";
import type { TaskDetails } from "./TaskDetails";

/** What one channel heard of three lives of one board: every state of each, as its publisher sent it. */
export const heard: Published[] = [
  {
    "kind": "board",
    "life": 1,
    "stage": {
      "kind": "loading"
    },
    "version": 0,
    "ws": "ws-1"
  },
  {
    "kind": "board",
    "life": 1,
    "stage": {
      "board": {
        "board": {
          "caps": {
            "body": 8192,
            "comment": 4000,
            "label": 24,
            "labels": 5,
            "title": 120
          },
          "createStatuses": [
            "todo",
            "backlog"
          ],
          "defaultPriority": "normal",
          "kinds": [
            "task",
            "epic"
          ],
          "open": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review"
          ],
          "person": "user",
          "priorities": [
            "high",
            "normal",
            "low"
          ],
          "statuses": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "underEpic": [
            "task"
          ]
        },
        "rev": 0,
        "saving": {
          "kind": "saved"
        },
        "tasks": [],
        "teams": {}
      },
      "kind": "ready"
    },
    "version": 1,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the brief",
          "uid": "uid-1",
          "updated": 1010
        }
      }
    ],
    "changed": [],
    "details": [],
    "from": 1,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 1,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 1
        },
        "labels": [],
        "newTaskEpics": [],
        "queue": [
          "task-1"
        ]
      }
    },
    "teamsGone": [],
    "to": 2,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 2,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 1,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 3,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the brief",
          "uid": "uid-1",
          "updated": 1020
        }
      }
    ],
    "details": [
      {
        "body": null,
        "briefs": null,
        "comments": {
          "entries": [
            {
              "at": 1020,
              "body": "On it.",
              "from": "user",
              "n": 1
            }
          ],
          "from": 0,
          "task": "uid-1"
        },
        "task": "uid-1"
      }
    ],
    "from": 3,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 2,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {},
    "teamsGone": [],
    "to": 4,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 4,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 2,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 5,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1030
        }
      }
    ],
    "details": [
      {
        "body": "Two pages.",
        "briefs": {
          "entries": [
            {
              "body": "",
              "v": 1
            }
          ],
          "from": 0,
          "task": "uid-1"
        },
        "comments": null,
        "task": "uid-1"
      }
    ],
    "from": 5,
    "kind": "delta",
    "life": 1,
    "log": [
      {
        "entries": [
          {
            "at": 1030,
            "field": "title",
            "from": "user",
            "now": "Write the whole brief",
            "was": "Write the brief"
          },
          {
            "at": 1030,
            "field": "body",
            "from": "user",
            "now": "2",
            "was": "1"
          }
        ],
        "from": 0,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 3,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {},
    "teamsGone": [],
    "to": 6,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 6,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 3,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 7,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [
            "task-1"
          ],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [
            "task-1"
          ],
          "refusedMoves": [],
          "transferRefusal": {
            "blockers": [
              "task-1"
            ],
            "dependants": [],
            "kind": "transfer-linked"
          },
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1040,
          "id": "task-2",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Review the brief",
          "uid": "uid-4",
          "updated": 1040
        }
      }
    ],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": {
            "blockers": [],
            "dependants": [
              "task-2"
            ],
            "kind": "transfer-linked"
          },
          "transferStops": [],
          "unblocks": [
            "task-2"
          ]
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1030
        }
      }
    ],
    "details": [],
    "from": 7,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 4,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 2
        },
        "labels": [],
        "newTaskEpics": [],
        "queue": [
          "task-1",
          "task-2"
        ]
      }
    },
    "teamsGone": [],
    "to": 8,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 8,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 4,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 9,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": {
            "blockers": [],
            "dependants": [
              "task-2"
            ],
            "kind": "transfer-linked"
          },
          "transferStops": [],
          "unblocks": [
            "task-2"
          ]
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1050
        }
      }
    ],
    "details": [],
    "from": 9,
    "kind": "delta",
    "life": 1,
    "log": [
      {
        "entries": [
          {
            "at": 1050,
            "field": "labels",
            "from": "user",
            "now": "docs",
            "was": null
          }
        ],
        "from": 2,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 2
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [],
        "queue": [
          "task-1",
          "task-2"
        ]
      }
    },
    "teamsGone": [],
    "to": 10,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 10,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 11,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 11,
    "kind": "delta",
    "life": 1,
    "log": [],
    "removed": [],
    "retiring": true,
    "rev": 5,
    "saving": null,
    "teams": {},
    "teamsGone": [],
    "to": 12,
    "ws": "ws-1"
  },
  {
    "kind": "gone",
    "life": 1,
    "ws": "ws-1"
  },
  {
    "kind": "board",
    "life": 2,
    "stage": {
      "kind": "loading"
    },
    "version": 0,
    "ws": "ws-1"
  },
  {
    "kind": "board",
    "life": 2,
    "stage": {
      "board": {
        "board": {
          "caps": {
            "body": 8192,
            "comment": 4000,
            "label": 24,
            "labels": 5,
            "title": 120
          },
          "createStatuses": [
            "todo",
            "backlog"
          ],
          "defaultPriority": "normal",
          "kinds": [
            "task",
            "epic"
          ],
          "open": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review"
          ],
          "person": "user",
          "priorities": [
            "high",
            "normal",
            "low"
          ],
          "statuses": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "underEpic": [
            "task"
          ]
        },
        "rev": 0,
        "saving": {
          "kind": "saved"
        },
        "tasks": [
          {
            "facts": {
              "blockedBy": [],
              "copiedFrom": null,
              "copies": [],
              "epic": null,
              "epicTasks": null,
              "issuable": true,
              "moves": [
                "backlog",
                "in-progress",
                "blocked",
                "review",
                "done",
                "cancelled"
              ],
              "openBlockers": [],
              "refusedMoves": [],
              "transferRefusal": {
                "blockers": [],
                "dependants": [
                  "task-2"
                ],
                "kind": "transfer-linked"
              },
              "transferStops": [],
              "unblocks": [
                "task-2"
              ]
            },
            "head": {
              "artifacts": [],
              "assignee": null,
              "author": "user",
              "bodyV": 2,
              "created": 1010,
              "id": "task-1",
              "kind": "task",
              "labels": [
                "docs"
              ],
              "priority": "normal",
              "status": "todo",
              "teamId": "team-1",
              "title": "Write the whole brief",
              "uid": "uid-1",
              "updated": 1050
            }
          },
          {
            "facts": {
              "blockedBy": [
                "task-1"
              ],
              "copiedFrom": null,
              "copies": [],
              "epic": null,
              "epicTasks": null,
              "issuable": false,
              "moves": [
                "backlog",
                "in-progress",
                "blocked",
                "review",
                "done",
                "cancelled"
              ],
              "openBlockers": [
                "task-1"
              ],
              "refusedMoves": [],
              "transferRefusal": {
                "blockers": [
                  "task-1"
                ],
                "dependants": [],
                "kind": "transfer-linked"
              },
              "transferStops": [],
              "unblocks": []
            },
            "head": {
              "artifacts": [],
              "assignee": null,
              "author": "user",
              "bodyV": 1,
              "created": 1040,
              "id": "task-2",
              "kind": "task",
              "labels": [],
              "priority": "normal",
              "status": "todo",
              "teamId": "team-1",
              "title": "Review the brief",
              "uid": "uid-4",
              "updated": 1040
            }
          }
        ],
        "teams": {
          "team-1": {
            "awaiting": [],
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 0,
              "in-progress": 0,
              "review": 0,
              "todo": 2
            },
            "labels": [
              "docs"
            ],
            "newTaskEpics": [],
            "queue": [
              "task-1",
              "task-2"
            ]
          }
        }
      },
      "kind": "ready"
    },
    "version": 1,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [
            "task-1"
          ],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [
            "task-1"
          ],
          "refusedMoves": [],
          "transferRefusal": {
            "blockers": [
              "task-1"
            ],
            "dependants": [],
            "kind": "transfer-linked"
          },
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1040,
          "id": "task-2",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Review the brief",
          "uid": "uid-4",
          "updated": 1010
        }
      }
    ],
    "details": [
      {
        "body": null,
        "briefs": null,
        "comments": {
          "entries": [
            {
              "at": 1010,
              "body": "Waiting on the brief.",
              "from": "user",
              "n": 1
            }
          ],
          "from": 0,
          "task": "uid-4"
        },
        "task": "uid-4"
      }
    ],
    "from": 1,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 1,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {},
    "teamsGone": [],
    "to": 2,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 2,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 1,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 3,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [
            "task-1"
          ],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [
            "task-1"
          ],
          "refusedMoves": [],
          "transferRefusal": {
            "blockers": [
              "task-1"
            ],
            "dependants": [],
            "kind": "transfer-linked"
          },
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1040,
          "id": "task-2",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Review both briefs",
          "uid": "uid-4",
          "updated": 1020
        }
      }
    ],
    "details": [],
    "from": 3,
    "kind": "delta",
    "life": 2,
    "log": [
      {
        "entries": [
          {
            "at": 1020,
            "field": "title",
            "from": "user",
            "now": "Review both briefs",
            "was": "Review the brief"
          }
        ],
        "from": 0,
        "task": "uid-4"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 2,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {},
    "teamsGone": [],
    "to": 4,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1050
        }
      }
    ],
    "details": [],
    "from": 4,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [
      "uid-4"
    ],
    "retiring": false,
    "rev": 2,
    "saving": {
      "kind": "saved"
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 1
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [],
        "queue": [
          "task-1"
        ]
      }
    },
    "teamsGone": [],
    "to": 12,
    "ws": "ws-1"
  },
  {
    "kind": "withdrawn",
    "life": 2,
    "notices": [
      {
        "id": 1,
        "refusal": {
          "id": "task-2",
          "kind": "unknown-task"
        },
        "rev": 2,
        "tasks": [
          "task-2"
        ]
      }
    ],
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1030,
          "id": "task-3",
          "kind": "task",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-2",
          "title": "Ship the site",
          "uid": "uid-site",
          "updated": 1030
        }
      }
    ],
    "changed": [],
    "details": [],
    "from": 12,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 3,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-2": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 1
        },
        "labels": [],
        "newTaskEpics": [],
        "queue": [
          "task-3"
        ]
      }
    },
    "teamsGone": [],
    "to": 13,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 13,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 3,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 14,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 14,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [
      "uid-site"
    ],
    "retiring": false,
    "rev": 4,
    "saving": null,
    "teams": {},
    "teamsGone": [
      "team-2"
    ],
    "to": 15,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": {
            "id": "task-1",
            "kind": "task"
          },
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1040,
          "id": "task-4",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-copy",
          "updated": 1040
        }
      }
    ],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [
            "task-4"
          ],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1050
        }
      }
    ],
    "details": [
      {
        "body": "Two pages.",
        "briefs": null,
        "comments": null,
        "task": "uid-copy"
      }
    ],
    "from": 15,
    "kind": "delta",
    "life": 2,
    "log": [
      {
        "entries": [
          {
            "at": 1040,
            "field": "copiedTo",
            "from": "user",
            "now": "task-4",
            "was": null
          }
        ],
        "from": 3,
        "task": "uid-1"
      },
      {
        "entries": [
          {
            "at": 1040,
            "field": "copiedFrom",
            "from": "user",
            "now": "task-1",
            "was": null
          }
        ],
        "from": 0,
        "task": "uid-copy"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 2
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [],
        "queue": [
          "task-1",
          "task-4"
        ]
      }
    },
    "teamsGone": [],
    "to": 16,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-4",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Another's task",
          "uid": "uid-another",
          "updated": 1050
        }
      }
    ],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [
            "task-5"
          ],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1050
        }
      },
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": {
            "id": "task-1",
            "kind": "task"
          },
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1040,
          "id": "task-5",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-copy",
          "updated": 1040
        }
      }
    ],
    "details": [
      {
        "body": "Two pages.",
        "briefs": null,
        "comments": null,
        "task": "uid-another"
      }
    ],
    "from": 16,
    "kind": "delta",
    "life": 2,
    "log": [
      {
        "entries": [
          {
            "at": 1040,
            "field": "copiedTo",
            "from": "user",
            "now": "task-5",
            "was": null
          }
        ],
        "from": 3,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": null,
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 3
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [],
        "queue": [
          "task-1",
          "task-4",
          "task-5"
        ]
      }
    },
    "teamsGone": [],
    "to": 18,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 18,
    "kind": "delta",
    "life": 2,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 19,
    "ws": "ws-1"
  },
  {
    "kind": "gone",
    "life": 2,
    "ws": "ws-1"
  },
  {
    "kind": "board",
    "life": 3,
    "stage": {
      "kind": "loading"
    },
    "version": 0,
    "ws": "ws-1"
  },
  {
    "kind": "board",
    "life": 3,
    "stage": {
      "board": {
        "board": {
          "caps": {
            "body": 8192,
            "comment": 4000,
            "label": 24,
            "labels": 5,
            "title": 120
          },
          "createStatuses": [
            "todo",
            "backlog"
          ],
          "defaultPriority": "normal",
          "kinds": [
            "task",
            "epic"
          ],
          "open": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review"
          ],
          "person": "user",
          "priorities": [
            "high",
            "normal",
            "low"
          ],
          "statuses": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "underEpic": [
            "task"
          ]
        },
        "rev": 0,
        "saving": {
          "kind": "saved"
        },
        "tasks": [
          {
            "facts": {
              "blockedBy": [],
              "copiedFrom": null,
              "copies": [
                "task-5"
              ],
              "epic": null,
              "epicTasks": null,
              "issuable": true,
              "moves": [
                "backlog",
                "in-progress",
                "blocked",
                "review",
                "done",
                "cancelled"
              ],
              "openBlockers": [],
              "refusedMoves": [],
              "transferRefusal": null,
              "transferStops": [],
              "unblocks": []
            },
            "head": {
              "artifacts": [],
              "assignee": null,
              "author": "user",
              "bodyV": 2,
              "created": 1010,
              "id": "task-1",
              "kind": "task",
              "labels": [
                "docs"
              ],
              "priority": "normal",
              "status": "todo",
              "teamId": "team-1",
              "title": "Write the whole brief",
              "uid": "uid-1",
              "updated": 1050
            }
          },
          {
            "facts": {
              "blockedBy": [],
              "copiedFrom": null,
              "copies": [],
              "epic": null,
              "epicTasks": null,
              "issuable": true,
              "moves": [
                "backlog",
                "in-progress",
                "blocked",
                "review",
                "done",
                "cancelled"
              ],
              "openBlockers": [],
              "refusedMoves": [],
              "transferRefusal": null,
              "transferStops": [],
              "unblocks": []
            },
            "head": {
              "artifacts": [],
              "assignee": null,
              "author": "user",
              "bodyV": 2,
              "created": 1010,
              "id": "task-4",
              "kind": "task",
              "labels": [
                "docs"
              ],
              "priority": "normal",
              "status": "todo",
              "teamId": "team-1",
              "title": "Another's task",
              "uid": "uid-another",
              "updated": 1050
            }
          },
          {
            "facts": {
              "blockedBy": [],
              "copiedFrom": {
                "id": "task-1",
                "kind": "task"
              },
              "copies": [],
              "epic": null,
              "epicTasks": null,
              "issuable": true,
              "moves": [
                "backlog",
                "in-progress",
                "blocked",
                "review",
                "done",
                "cancelled"
              ],
              "openBlockers": [],
              "refusedMoves": [],
              "transferRefusal": null,
              "transferStops": [],
              "unblocks": []
            },
            "head": {
              "artifacts": [],
              "assignee": null,
              "author": "user",
              "bodyV": 1,
              "created": 1040,
              "id": "task-5",
              "kind": "task",
              "labels": [
                "docs"
              ],
              "priority": "normal",
              "status": "todo",
              "teamId": "team-1",
              "title": "Write the whole brief",
              "uid": "uid-copy",
              "updated": 1040
            }
          }
        ],
        "teams": {
          "team-1": {
            "awaiting": [],
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 0,
              "in-progress": 0,
              "review": 0,
              "todo": 3
            },
            "labels": [
              "docs"
            ],
            "newTaskEpics": [],
            "queue": [
              "task-1",
              "task-4",
              "task-5"
            ]
          }
        }
      },
      "kind": "ready"
    },
    "version": 1,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": {
            "admitsWork": true,
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 0,
              "in-progress": 0,
              "review": 0,
              "todo": 0
            },
            "progress": {
              "cancelled": 0,
              "done": 0,
              "open": 0
            }
          },
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-6",
          "kind": "epic",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Ship the docs",
          "uid": "uid-epic",
          "updated": 1010
        }
      }
    ],
    "changed": [],
    "details": [],
    "from": 1,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 1,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 0,
          "todo": 4
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-1",
          "task-4",
          "task-6",
          "task-5"
        ]
      }
    },
    "teamsGone": [],
    "to": 2,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 2,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 1,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 3,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [
            "task-5"
          ],
          "epic": "task-6",
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1020
        }
      },
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": {
            "admitsWork": true,
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 0,
              "in-progress": 0,
              "review": 0,
              "todo": 1
            },
            "progress": {
              "cancelled": 0,
              "done": 0,
              "open": 1
            }
          },
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review"
          ],
          "openBlockers": [],
          "refusedMoves": [
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-1",
                    "status": "todo"
                  }
                ]
              },
              "to": "done"
            },
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-1",
                    "status": "todo"
                  }
                ]
              },
              "to": "cancelled"
            }
          ],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-6",
          "kind": "epic",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Ship the docs",
          "uid": "uid-epic",
          "updated": 1010
        }
      }
    ],
    "details": [],
    "from": 3,
    "kind": "delta",
    "life": 3,
    "log": [
      {
        "entries": [
          {
            "at": 1020,
            "field": "parent",
            "from": "user",
            "now": "task-6",
            "was": null
          }
        ],
        "from": 4,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 2,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {},
    "teamsGone": [],
    "to": 4,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 4,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 2,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 5,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [
            "task-5"
          ],
          "epic": "task-6",
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "todo",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [
            "task-1"
          ],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "in-progress",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1030
        }
      },
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": {
            "admitsWork": true,
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 0,
              "in-progress": 1,
              "review": 0,
              "todo": 0
            },
            "progress": {
              "cancelled": 0,
              "done": 0,
              "open": 1
            }
          },
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review"
          ],
          "openBlockers": [],
          "refusedMoves": [
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-1",
                    "status": "in-progress"
                  }
                ]
              },
              "to": "done"
            },
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-1",
                    "status": "in-progress"
                  }
                ]
              },
              "to": "cancelled"
            }
          ],
          "transferRefusal": null,
          "transferStops": [
            "task-1"
          ],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-6",
          "kind": "epic",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Ship the docs",
          "uid": "uid-epic",
          "updated": 1010
        }
      }
    ],
    "details": [],
    "from": 5,
    "kind": "delta",
    "life": 3,
    "log": [
      {
        "entries": [
          {
            "at": 1030,
            "field": "status",
            "from": "user",
            "now": "in-progress",
            "was": "todo"
          }
        ],
        "from": 5,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 3,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 1,
          "review": 0,
          "todo": 3
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-1",
          "task-4",
          "task-6",
          "task-5"
        ]
      }
    },
    "teamsGone": [],
    "to": 6,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 6,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 3,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 7,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [
            "task-5"
          ],
          "epic": "task-6",
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [
            "task-1"
          ],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "review",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1040
        }
      },
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": {
            "admitsWork": true,
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 0,
              "in-progress": 0,
              "review": 1,
              "todo": 0
            },
            "progress": {
              "cancelled": 0,
              "done": 0,
              "open": 1
            }
          },
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review"
          ],
          "openBlockers": [],
          "refusedMoves": [
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-1",
                    "status": "review"
                  }
                ]
              },
              "to": "done"
            },
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-1",
                    "status": "review"
                  }
                ]
              },
              "to": "cancelled"
            }
          ],
          "transferRefusal": null,
          "transferStops": [
            "task-1"
          ],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-6",
          "kind": "epic",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Ship the docs",
          "uid": "uid-epic",
          "updated": 1010
        }
      }
    ],
    "details": [],
    "from": 7,
    "kind": "delta",
    "life": 3,
    "log": [
      {
        "entries": [
          {
            "at": 1040,
            "field": "status",
            "from": "user",
            "now": "review",
            "was": "in-progress"
          }
        ],
        "from": 6,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 4,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [
          "task-1"
        ],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 0,
          "in-progress": 0,
          "review": 1,
          "todo": 3
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-1",
          "task-4",
          "task-6",
          "task-5"
        ]
      }
    },
    "teamsGone": [],
    "to": 8,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 8,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 4,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 9,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [
            "task-5"
          ],
          "epic": "task-6",
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": {
            "kind": "transfer-closed",
            "status": "done"
          },
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "done",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1050
        }
      },
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": {
            "admitsWork": true,
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 1,
              "in-progress": 0,
              "review": 0,
              "todo": 0
            },
            "progress": {
              "cancelled": 0,
              "done": 1,
              "open": 0
            }
          },
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-6",
          "kind": "epic",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Ship the docs",
          "uid": "uid-epic",
          "updated": 1010
        }
      }
    ],
    "details": [],
    "from": 9,
    "kind": "delta",
    "life": 3,
    "log": [
      {
        "entries": [
          {
            "at": 1050,
            "field": "status",
            "from": "user",
            "now": "done",
            "was": "review"
          }
        ],
        "from": 7,
        "task": "uid-1"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 1,
          "in-progress": 0,
          "review": 0,
          "todo": 3
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-1",
          "task-4",
          "task-6",
          "task-5"
        ]
      }
    },
    "teamsGone": [],
    "to": 10,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 10,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 5,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 11,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": "task-6",
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1060,
          "id": "task-7",
          "kind": "task",
          "labels": [],
          "priority": "high",
          "status": "todo",
          "teamId": "team-1",
          "title": "Fix the index",
          "uid": "uid-urgent",
          "updated": 1060
        }
      }
    ],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": null,
          "epicTasks": {
            "admitsWork": true,
            "counts": {
              "backlog": 0,
              "blocked": 0,
              "cancelled": 0,
              "done": 1,
              "in-progress": 0,
              "review": 0,
              "todo": 1
            },
            "progress": {
              "cancelled": 0,
              "done": 1,
              "open": 1
            }
          },
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review"
          ],
          "openBlockers": [],
          "refusedMoves": [
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-7",
                    "status": "todo"
                  }
                ]
              },
              "to": "done"
            },
            {
              "refusal": {
                "kind": "epic-has-open-work",
                "open": [
                  {
                    "id": "task-7",
                    "status": "todo"
                  }
                ]
              },
              "to": "cancelled"
            }
          ],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1010,
          "id": "task-6",
          "kind": "epic",
          "labels": [],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Ship the docs",
          "uid": "uid-epic",
          "updated": 1010
        }
      }
    ],
    "details": [],
    "from": 11,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 6,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 1,
          "in-progress": 0,
          "review": 0,
          "todo": 4
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-7",
          "task-1",
          "task-4",
          "task-6",
          "task-5"
        ]
      }
    },
    "teamsGone": [],
    "to": 12,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 12,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 6,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 13,
    "ws": "ws-1"
  },
  {
    "born": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": {
            "id": "task-5",
            "kind": "task"
          },
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1070,
          "id": "task-8",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-copy-2",
          "updated": 1070
        }
      }
    ],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": {
            "id": "task-1",
            "kind": "task"
          },
          "copies": [
            "task-8"
          ],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1040,
          "id": "task-5",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-copy",
          "updated": 1040
        }
      }
    ],
    "details": [
      {
        "body": "Two pages.",
        "briefs": null,
        "comments": null,
        "task": "uid-copy-2"
      }
    ],
    "from": 13,
    "kind": "delta",
    "life": 3,
    "log": [
      {
        "entries": [
          {
            "at": 1070,
            "field": "copiedTo",
            "from": "user",
            "now": "task-8",
            "was": null
          }
        ],
        "from": 1,
        "task": "uid-copy"
      },
      {
        "entries": [
          {
            "at": 1070,
            "field": "copiedFrom",
            "from": "user",
            "now": "task-5",
            "was": null
          }
        ],
        "from": 0,
        "task": "uid-copy-2"
      }
    ],
    "removed": [],
    "retiring": false,
    "rev": 7,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 1,
          "in-progress": 0,
          "review": 0,
          "todo": 5
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-7",
          "task-1",
          "task-4",
          "task-6",
          "task-5",
          "task-8"
        ]
      }
    },
    "teamsGone": [],
    "to": 14,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 14,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 7,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 15,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": {
            "id": "task-5",
            "kind": "task"
          },
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1070,
          "id": "task-8",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-copy-2",
          "updated": 1080
        }
      }
    ],
    "details": [
      {
        "body": null,
        "briefs": null,
        "comments": {
          "entries": [
            {
              "at": 1080,
              "body": "Its source went.",
              "from": "user",
              "n": 1
            }
          ],
          "from": 0,
          "task": "uid-copy-2"
        },
        "task": "uid-copy-2"
      }
    ],
    "from": 15,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 8,
    "saving": {
      "fault": null,
      "kind": "owed",
      "retrying": true,
      "store": null
    },
    "teams": {},
    "teamsGone": [],
    "to": 16,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": null,
          "copies": [],
          "epic": "task-6",
          "epicTasks": null,
          "issuable": false,
          "moves": [
            "backlog",
            "todo",
            "in-progress",
            "blocked",
            "review",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": {
            "kind": "transfer-closed",
            "status": "done"
          },
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 2,
          "created": 1010,
          "id": "task-1",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "done",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-1",
          "updated": 1050
        }
      },
      {
        "facts": {
          "blockedBy": [],
          "copiedFrom": {
            "kind": "gone"
          },
          "copies": [],
          "epic": null,
          "epicTasks": null,
          "issuable": true,
          "moves": [
            "backlog",
            "in-progress",
            "blocked",
            "review",
            "done",
            "cancelled"
          ],
          "openBlockers": [],
          "refusedMoves": [],
          "transferRefusal": null,
          "transferStops": [],
          "unblocks": []
        },
        "head": {
          "artifacts": [],
          "assignee": null,
          "author": "user",
          "bodyV": 1,
          "created": 1070,
          "id": "task-8",
          "kind": "task",
          "labels": [
            "docs"
          ],
          "priority": "normal",
          "status": "todo",
          "teamId": "team-1",
          "title": "Write the whole brief",
          "uid": "uid-copy-2",
          "updated": 1080
        }
      }
    ],
    "details": [],
    "from": 16,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [
      "uid-copy"
    ],
    "retiring": false,
    "rev": 8,
    "saving": null,
    "teams": {
      "team-1": {
        "awaiting": [],
        "counts": {
          "backlog": 0,
          "blocked": 0,
          "cancelled": 0,
          "done": 1,
          "in-progress": 0,
          "review": 0,
          "todo": 4
        },
        "labels": [
          "docs"
        ],
        "newTaskEpics": [
          "task-6"
        ],
        "queue": [
          "task-7",
          "task-1",
          "task-4",
          "task-6",
          "task-8"
        ]
      }
    },
    "teamsGone": [],
    "to": 18,
    "ws": "ws-1"
  },
  {
    "born": [],
    "changed": [],
    "details": [],
    "from": 18,
    "kind": "delta",
    "life": 3,
    "log": [],
    "removed": [],
    "retiring": false,
    "rev": 8,
    "saving": {
      "kind": "saved"
    },
    "teams": {},
    "teamsGone": [],
    "to": 19,
    "ws": "ws-1"
  },
  {
    "kind": "gone",
    "life": 3,
    "ws": "ws-1"
  }
];

/** What a page subscribing at each state would be shown first: the board whole. */
export const fresh: { life: number; version: number; board: Published }[] = [
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "kind": "loading"
      },
      "version": 0,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 0
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 0,
          "saving": {
            "kind": "saved"
          },
          "tasks": [],
          "teams": {}
        },
        "kind": "ready"
      },
      "version": 1,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 1
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 1,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the brief",
                "uid": "uid-1",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 2,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 2
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 1,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the brief",
                "uid": "uid-1",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 3,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 3
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the brief",
                "uid": "uid-1",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 4,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 4
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the brief",
                "uid": "uid-1",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 5,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 5
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 3,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1030
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 6,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 6
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 3,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1030
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 7,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 7
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 4,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1030
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 8,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 8
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 4,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1030
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 9,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 9
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 10,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 10
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 11,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 11
  },
  {
    "board": {
      "kind": "board",
      "life": 1,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "retiring"
      },
      "version": 12,
      "ws": "ws-1"
    },
    "life": 1,
    "version": 12
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "kind": "loading"
      },
      "version": 0,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 0
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 0,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 1,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 1
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 1,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 2,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 2
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 1,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review the brief",
                "uid": "uid-4",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 3,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 3
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 4,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 4
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 5,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 5
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 6,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 6
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 7,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 7
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 8,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 8
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 9,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 9
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 10,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 10
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [],
                  "dependants": [
                    "task-2"
                  ],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": [
                  "task-2"
                ]
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [
                  "task-1"
                ],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [
                  "task-1"
                ],
                "refusedMoves": [],
                "transferRefusal": {
                  "blockers": [
                    "task-1"
                  ],
                  "dependants": [],
                  "kind": "transfer-linked"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-2",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Review both briefs",
                "uid": "uid-4",
                "updated": 1020
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-2"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 11,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 11
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 12,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 12
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 3,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1030,
                "id": "task-3",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-2",
                "title": "Ship the site",
                "uid": "uid-site",
                "updated": 1030
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            },
            "team-2": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-3"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 13,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 13
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 3,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1030,
                "id": "task-3",
                "kind": "task",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-2",
                "title": "Ship the site",
                "uid": "uid-site",
                "updated": 1030
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            },
            "team-2": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [],
              "newTaskEpics": [],
              "queue": [
                "task-3"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 14,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 14
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 4,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 1
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 15,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 15
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-4"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-4"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 16,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 16
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-4"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 2
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-4"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 17,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 17
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-4",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 18,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 18
  },
  {
    "board": {
      "kind": "board",
      "life": 2,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-4",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 19,
      "ws": "ws-1"
    },
    "life": 2,
    "version": 19
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "kind": "loading"
      },
      "version": 0,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 0
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 0,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [],
              "queue": [
                "task-1",
                "task-4",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 1,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 1
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 1,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 0
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 2,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 2
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 1,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 0
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 3,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 3
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1020
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 4,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 4
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 2,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1020
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 5,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 5
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 3,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "in-progress",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1030
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 1,
                    "review": 0,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "in-progress"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "in-progress"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 1,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 6,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 6
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 3,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "in-progress",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1030
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 1,
                    "review": 0,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "in-progress"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "in-progress"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 1,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 7,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 7
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 4,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "review",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 0,
                    "review": 1,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "review"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "review"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [
                "task-1"
              ],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 1,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 8,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 8
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 4,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "review",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 0,
                    "in-progress": 0,
                    "review": 1,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 0,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "review"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-1",
                          "status": "review"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [
                  "task-1"
                ],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [
                "task-1"
              ],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 0,
                "in-progress": 0,
                "review": 1,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 9,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 9
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 0
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 10,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 10
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 5,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 0
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 0
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 3
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 11,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 11
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 6,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 12,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 12
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 6,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-5"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 13,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 13
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 7,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [
                  "task-8"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-5",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1070,
                "id": "task-8",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy-2",
                "updated": 1070
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 5
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-5",
                "task-8"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 14,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 14
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 7,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [
                  "task-8"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-5",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1070,
                "id": "task-8",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy-2",
                "updated": 1070
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 5
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-5",
                "task-8"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 15,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 15
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 8,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [
                  "task-8"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-5",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1070,
                "id": "task-8",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy-2",
                "updated": 1080
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 5
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-5",
                "task-8"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 16,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 16
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 8,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [
                  "task-5"
                ],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-1",
                  "kind": "task"
                },
                "copies": [
                  "task-8"
                ],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1040,
                "id": "task-5",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy",
                "updated": 1040
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "id": "task-5",
                  "kind": "task"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1070,
                "id": "task-8",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy-2",
                "updated": 1080
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 5
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-5",
                "task-8"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 17,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 17
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 8,
          "saving": {
            "fault": null,
            "kind": "owed",
            "retrying": true,
            "store": null
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "kind": "gone"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1070,
                "id": "task-8",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy-2",
                "updated": 1080
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-8"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 18,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 18
  },
  {
    "board": {
      "kind": "board",
      "life": 3,
      "stage": {
        "board": {
          "board": {
            "caps": {
              "body": 8192,
              "comment": 4000,
              "label": 24,
              "labels": 5,
              "title": 120
            },
            "createStatuses": [
              "todo",
              "backlog"
            ],
            "defaultPriority": "normal",
            "kinds": [
              "task",
              "epic"
            ],
            "open": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review"
            ],
            "person": "user",
            "priorities": [
              "high",
              "normal",
              "low"
            ],
            "statuses": [
              "backlog",
              "todo",
              "in-progress",
              "blocked",
              "review",
              "done",
              "cancelled"
            ],
            "underEpic": [
              "task"
            ]
          },
          "rev": 8,
          "saving": {
            "kind": "saved"
          },
          "tasks": [
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": false,
                "moves": [
                  "backlog",
                  "todo",
                  "in-progress",
                  "blocked",
                  "review",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": {
                  "kind": "transfer-closed",
                  "status": "done"
                },
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-1",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "done",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-1",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 2,
                "created": 1010,
                "id": "task-4",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Another's task",
                "uid": "uid-another",
                "updated": 1050
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": null,
                "epicTasks": {
                  "admitsWork": true,
                  "counts": {
                    "backlog": 0,
                    "blocked": 0,
                    "cancelled": 0,
                    "done": 1,
                    "in-progress": 0,
                    "review": 0,
                    "todo": 1
                  },
                  "progress": {
                    "cancelled": 0,
                    "done": 1,
                    "open": 1
                  }
                },
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review"
                ],
                "openBlockers": [],
                "refusedMoves": [
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "done"
                  },
                  {
                    "refusal": {
                      "kind": "epic-has-open-work",
                      "open": [
                        {
                          "id": "task-7",
                          "status": "todo"
                        }
                      ]
                    },
                    "to": "cancelled"
                  }
                ],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1010,
                "id": "task-6",
                "kind": "epic",
                "labels": [],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Ship the docs",
                "uid": "uid-epic",
                "updated": 1010
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": null,
                "copies": [],
                "epic": "task-6",
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1060,
                "id": "task-7",
                "kind": "task",
                "labels": [],
                "priority": "high",
                "status": "todo",
                "teamId": "team-1",
                "title": "Fix the index",
                "uid": "uid-urgent",
                "updated": 1060
              }
            },
            {
              "facts": {
                "blockedBy": [],
                "copiedFrom": {
                  "kind": "gone"
                },
                "copies": [],
                "epic": null,
                "epicTasks": null,
                "issuable": true,
                "moves": [
                  "backlog",
                  "in-progress",
                  "blocked",
                  "review",
                  "done",
                  "cancelled"
                ],
                "openBlockers": [],
                "refusedMoves": [],
                "transferRefusal": null,
                "transferStops": [],
                "unblocks": []
              },
              "head": {
                "artifacts": [],
                "assignee": null,
                "author": "user",
                "bodyV": 1,
                "created": 1070,
                "id": "task-8",
                "kind": "task",
                "labels": [
                  "docs"
                ],
                "priority": "normal",
                "status": "todo",
                "teamId": "team-1",
                "title": "Write the whole brief",
                "uid": "uid-copy-2",
                "updated": 1080
              }
            }
          ],
          "teams": {
            "team-1": {
              "awaiting": [],
              "counts": {
                "backlog": 0,
                "blocked": 0,
                "cancelled": 0,
                "done": 1,
                "in-progress": 0,
                "review": 0,
                "todo": 4
              },
              "labels": [
                "docs"
              ],
              "newTaskEpics": [
                "task-6"
              ],
              "queue": [
                "task-7",
                "task-1",
                "task-4",
                "task-6",
                "task-8"
              ]
            }
          }
        },
        "kind": "ready"
      },
      "version": 19,
      "ws": "ws-1"
    },
    "life": 3,
    "version": 19
  }
];

/** Each task's details as the page reads them at each state that holds the board. */
export const details: { life: number; version: number; task: TaskDetails }[] = [
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-1",
      "log": [],
      "uid": "uid-1"
    },
    "version": 2
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-1",
      "log": [],
      "uid": "uid-1"
    },
    "version": 3
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [],
      "uid": "uid-1"
    },
    "version": 4
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [],
      "uid": "uid-1"
    },
    "version": 5
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        }
      ],
      "uid": "uid-1"
    },
    "version": 6
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        }
      ],
      "uid": "uid-1"
    },
    "version": 7
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        }
      ],
      "uid": "uid-1"
    },
    "version": 8
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 8
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        }
      ],
      "uid": "uid-1"
    },
    "version": 9
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 9
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 10
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 10
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 11
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 11
  },
  {
    "life": 1,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 12
  },
  {
    "life": 1,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 12
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 1
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 1
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 2
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 2
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 3
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [],
      "uid": "uid-4"
    },
    "version": 3
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 4
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 4
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 5
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 5
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 6
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 6
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 7
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 7
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 8
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 8
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 9
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 9
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 10
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 10
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 11
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1010,
          "body": "Waiting on the brief.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-2",
      "log": [
        {
          "at": 1020,
          "field": "title",
          "from": "user",
          "now": "Review both briefs",
          "was": "Review the brief"
        }
      ],
      "uid": "uid-4"
    },
    "version": 11
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 12
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 13
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-3",
      "log": [],
      "uid": "uid-site"
    },
    "version": 13
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 14
  },
  {
    "life": 2,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-3",
      "log": [],
      "uid": "uid-site"
    },
    "version": 14
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 15
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-4",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 16
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 16
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-4",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 17
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 17
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 18
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 18
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 18
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 19
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 19
  },
  {
    "life": 2,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 19
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 1
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 1
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 1
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 2
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 2
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 2
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 2
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 3
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 3
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 3
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 3
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 4
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 4
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 4
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 4
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        }
      ],
      "uid": "uid-1"
    },
    "version": 5
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 5
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 5
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 5
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        }
      ],
      "uid": "uid-1"
    },
    "version": 6
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 6
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 6
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 6
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        }
      ],
      "uid": "uid-1"
    },
    "version": 7
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 7
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 7
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 7
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        }
      ],
      "uid": "uid-1"
    },
    "version": 8
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 8
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 8
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 8
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        }
      ],
      "uid": "uid-1"
    },
    "version": 9
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 9
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 9
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 9
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 10
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 10
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 10
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 10
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 11
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 11
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 11
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 11
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 12
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 12
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 12
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 12
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 12
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 13
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 13
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 13
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 13
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 13
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 14
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 14
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        },
        {
          "at": 1070,
          "field": "copiedTo",
          "from": "user",
          "now": "task-8",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 14
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 14
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 14
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-8",
      "log": [
        {
          "at": 1070,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-copy-2"
    },
    "version": 14
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 15
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 15
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        },
        {
          "at": 1070,
          "field": "copiedTo",
          "from": "user",
          "now": "task-8",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 15
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 15
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 15
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-8",
      "log": [
        {
          "at": 1070,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-copy-2"
    },
    "version": 15
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 16
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 16
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        },
        {
          "at": 1070,
          "field": "copiedTo",
          "from": "user",
          "now": "task-8",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 16
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 16
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 16
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1080,
          "body": "Its source went.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-8",
      "log": [
        {
          "at": 1070,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-copy-2"
    },
    "version": 16
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 17
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 17
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-5",
      "log": [
        {
          "at": 1040,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-1",
          "was": null
        },
        {
          "at": 1070,
          "field": "copiedTo",
          "from": "user",
          "now": "task-8",
          "was": null
        }
      ],
      "uid": "uid-copy"
    },
    "version": 17
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 17
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 17
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1080,
          "body": "Its source went.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-8",
      "log": [
        {
          "at": 1070,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-copy-2"
    },
    "version": 17
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 18
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 18
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 18
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 18
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1080,
          "body": "Its source went.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-8",
      "log": [
        {
          "at": 1070,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-copy-2"
    },
    "version": 18
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [
        {
          "body": "",
          "v": 1
        }
      ],
      "comments": [
        {
          "at": 1020,
          "body": "On it.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-1",
      "log": [
        {
          "at": 1030,
          "field": "title",
          "from": "user",
          "now": "Write the whole brief",
          "was": "Write the brief"
        },
        {
          "at": 1030,
          "field": "body",
          "from": "user",
          "now": "2",
          "was": "1"
        },
        {
          "at": 1050,
          "field": "labels",
          "from": "user",
          "now": "docs",
          "was": null
        },
        {
          "at": 1040,
          "field": "copiedTo",
          "from": "user",
          "now": "task-5",
          "was": null
        },
        {
          "at": 1020,
          "field": "parent",
          "from": "user",
          "now": "task-6",
          "was": null
        },
        {
          "at": 1030,
          "field": "status",
          "from": "user",
          "now": "in-progress",
          "was": "todo"
        },
        {
          "at": 1040,
          "field": "status",
          "from": "user",
          "now": "review",
          "was": "in-progress"
        },
        {
          "at": 1050,
          "field": "status",
          "from": "user",
          "now": "done",
          "was": "review"
        }
      ],
      "uid": "uid-1"
    },
    "version": 19
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 2,
      "briefs": [],
      "comments": [],
      "id": "task-4",
      "log": [],
      "uid": "uid-another"
    },
    "version": 19
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-6",
      "log": [],
      "uid": "uid-epic"
    },
    "version": 19
  },
  {
    "life": 3,
    "task": {
      "body": "",
      "bodyV": 1,
      "briefs": [],
      "comments": [],
      "id": "task-7",
      "log": [],
      "uid": "uid-urgent"
    },
    "version": 19
  },
  {
    "life": 3,
    "task": {
      "body": "Two pages.",
      "bodyV": 1,
      "briefs": [],
      "comments": [
        {
          "at": 1080,
          "body": "Its source went.",
          "from": "user",
          "n": 1
        }
      ],
      "id": "task-8",
      "log": [
        {
          "at": 1070,
          "field": "copiedFrom",
          "from": "user",
          "now": "task-5",
          "was": null
        }
      ],
      "uid": "uid-copy-2"
    },
    "version": 19
  }
];
