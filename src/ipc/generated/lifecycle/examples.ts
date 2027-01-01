// Written by the lifecycle crate's test `the_wire_examples_are_written_beside_the_exported_types`. Do not edit.

import type { Due } from "./Due";
import type { Forgotten } from "./Forgotten";
import type { Outcome } from "./Outcome";
import type { Refusal } from "./Refusal";
import type { Reply } from "./Reply";
import type { StartProjection } from "./StartProjection";
import type { Versioned } from "./Versioned";

export const forgotten: Forgotten = {
  "panes": [
    "pane-9"
  ],
  "teams": [
    "team-gone"
  ],
  "workspaces": [
    "ws-gone"
  ]
};

export const verdicts: { source: { workspaceId: string; team: string | null; pane: string | null }; forgotten: boolean }[] = [
  {
    "forgotten": true,
    "source": {
      "pane": null,
      "team": null,
      "workspaceId": "ws-gone"
    }
  },
  {
    "forgotten": true,
    "source": {
      "pane": null,
      "team": "team-gone",
      "workspaceId": "ws-a"
    }
  },
  {
    "forgotten": true,
    "source": {
      "pane": "pane-9",
      "team": "team-1",
      "workspaceId": "ws-a"
    }
  },
  {
    "forgotten": false,
    "source": {
      "pane": "pane-1",
      "team": "team-1",
      "workspaceId": "ws-a"
    }
  },
  {
    "forgotten": false,
    "source": {
      "pane": "pane-1",
      "team": null,
      "workspaceId": "ws-a"
    }
  },
  {
    "forgotten": false,
    "source": {
      "pane": null,
      "team": null,
      "workspaceId": "ws-a"
    }
  }
];

export const refusals: Refusal[] = [
  {
    "kind": "alreadyClosing"
  },
  {
    "kind": "busy"
  },
  {
    "kind": "notFound"
  },
  {
    "kind": "barrierUp"
  },
  {
    "kind": "journalUnavailable"
  },
  {
    "kind": "journalStuck"
  },
  {
    "kind": "locationHeld"
  },
  {
    "kind": "targetLeaving"
  },
  {
    "kind": "archived"
  },
  {
    "kind": "projectNameRequired"
  },
  {
    "kind": "folderUnavailable",
    "path": "/missing"
  },
  {
    "kind": "duplicateFolder",
    "path": "/duplicate"
  },
  {
    "kind": "linkedFolder",
    "path": "/linked"
  },
  {
    "kind": "workspaceChanged"
  },
  {
    "kind": "blankCwd"
  },
  {
    "kind": "relativeCwd"
  },
  {
    "kind": "directoryRequired"
  },
  {
    "kind": "ambiguousDirectory",
    "path": "/wt"
  },
  {
    "kind": "markTooLong"
  },
  {
    "kind": "worktreeNotCreated",
    "path": "/wt/review",
    "reason": "no space"
  },
  {
    "kind": "teamNotMoved",
    "path": "/wt/review"
  },
  {
    "kind": "alreadyUp"
  },
  {
    "kind": "cannotStop"
  },
  {
    "kind": "cannotSuspend"
  },
  {
    "kind": "agentUnavailable"
  },
  {
    "kind": "provisioning"
  },
  {
    "kind": "sessionsDown"
  },
  {
    "kind": "forkStepExpired"
  },
  {
    "kind": "planExpired"
  },
  {
    "kind": "forkUnfinished"
  },
  {
    "kind": "changed"
  },
  {
    "kind": "rejected",
    "why": {
      "kind": "role",
      "role": "lead",
      "why": "taken"
    }
  }
];

export const replies: Reply[] = [
  {
    "answer": {
      "kind": "accepted",
      "minted": {
        "panes": [
          "pane-4"
        ],
        "team": "team-n",
        "workspace": null
      },
      "op": 9
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "leased",
      "permit": 2
    },
    "kind": "answered"
  },
  {
    "answer": {
      "attempt": 3,
      "kind": "admitted"
    },
    "kind": "answered"
  },
  {
    "answer": {
      "finishing": [
        1
      ],
      "kind": "booted"
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "pageActivated",
      "page": 2,
      "revision": 80
    },
    "kind": "answered"
  },
  {
    "answer": {
      "action": "handled",
      "kind": "exitObserved"
    },
    "kind": "answered"
  },
  {
    "answer": {
      "action": "leave",
      "kind": "exitObserved"
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "alreadyClosing"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "busy"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "notFound"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "barrierUp"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "journalUnavailable"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "journalStuck"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "locationHeld"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "targetLeaving"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "archived"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "projectNameRequired"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "folderUnavailable",
        "path": "/missing"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "duplicateFolder",
        "path": "/duplicate"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "linkedFolder",
        "path": "/linked"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "workspaceChanged"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "blankCwd"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "relativeCwd"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "directoryRequired"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "ambiguousDirectory",
        "path": "/wt"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "markTooLong"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "worktreeNotCreated",
        "path": "/wt/review",
        "reason": "no space"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "teamNotMoved",
        "path": "/wt/review"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "alreadyUp"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "cannotStop"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "cannotSuspend"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "agentUnavailable"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "provisioning"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "sessionsDown"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "forkStepExpired"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "planExpired"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "forkUnfinished"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "changed"
      }
    },
    "kind": "answered"
  },
  {
    "answer": {
      "kind": "refused",
      "refusal": {
        "kind": "rejected",
        "why": {
          "kind": "role",
          "role": "lead",
          "why": "taken"
        }
      }
    },
    "kind": "answered"
  },
  {
    "kind": "unavailable"
  },
  {
    "kind": "unknown"
  }
];

export const outcomes: Outcome[] = [
  {
    "kind": "applied",
    "revision": 4
  },
  {
    "kind": "seated",
    "panes": [
      "pane-4",
      "pane-6"
    ],
    "remote": [],
    "revision": 5
  },
  {
    "kind": "unchanged",
    "revision": null
  },
  {
    "kind": "rejected",
    "why": {
      "kind": "role",
      "role": "lead",
      "why": "taken"
    }
  },
  {
    "discard": {
      "ifNeverStarted": [
        "/store/fork.jsonl"
      ],
      "onceStarted": [
        "/kd/spec.json"
      ],
      "plugin": "keepdeck.cli-a"
    },
    "kind": "forked"
  },
  {
    "kind": "start",
    "result": {
      "kind": "probed",
      "result": "missing"
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "prepared",
      "result": {
        "kind": "ready",
        "plan": {
          "index": 0,
          "op": 9
        }
      }
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "prepared",
      "result": {
        "kind": "failed"
      }
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "stale",
      "seq": 4
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "measured",
      "result": {
        "cols": 120,
        "epoch": 5,
        "kind": "grid",
        "rows": 40
      }
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "measured",
      "result": {
        "epoch": 5,
        "kind": "notYet",
        "missing": "cell"
      }
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "measured",
      "result": {
        "code": "claimed",
        "epoch": 5,
        "kind": "fault"
      }
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "handedOff",
      "open": {
        "index": 0,
        "op": 9
      }
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "registry",
      "result": "live"
    }
  },
  {
    "kind": "start",
    "result": {
      "kind": "registry",
      "result": "noRegistry"
    }
  }
];

export const dues: Due[] = [
  {
    "cmd": {
      "draft": {
        "folders": [
          {
            "id": "root",
            "path": "/repo"
          }
        ],
        "name": "app",
        "worktreeBaseDir": null
      },
      "kind": "addWorkspace",
      "workspace": "ws-a"
    },
    "id": {
      "index": 0,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "expected": {
        "mark": null,
        "name": "",
        "worktreeBaseDir": null
      },
      "instance": "i",
      "kind": "applyWorkspaceEdit",
      "target": {
        "mark": null,
        "name": "",
        "worktreeBaseDir": null
      },
      "workspace": "ws-a"
    },
    "id": {
      "index": 1,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "draft": {
        "agentType": "cli-a"
      },
      "kind": "addTeam",
      "members": [
        {
          "assignmentUuid": "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f",
          "draft": {
            "agentType": "cli-a"
          },
          "pane": "pane-4"
        }
      ],
      "place": {
        "branch": null,
        "cwd": "/repo",
        "kind": "attached",
        "source": {
          "folderId": "root"
        }
      },
      "team": "team-n",
      "workspace": "ws-a"
    },
    "id": {
      "index": 2,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "retryTeam",
      "team": "team-n",
      "workspace": "ws-a"
    },
    "id": {
      "index": 3,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "branch": "kd/app/2",
      "cwd": "/wt/kd-app-2",
      "kind": "settleTeam",
      "team": "team-n",
      "workspace": "ws-a"
    },
    "id": {
      "index": 4,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "failTeam",
      "reason": "no space",
      "team": "team-n",
      "workspace": "ws-a"
    },
    "id": {
      "index": 5,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "draft": {
        "agentType": "cli-a"
      },
      "kind": "addPane",
      "pane": "pane-5",
      "team": "team-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 6,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "assignment": {
        "activity": null,
        "caller": "pane-2",
        "from": "impl-1",
        "fromRoleId": null,
        "role": "reviewer",
        "terminal": null
      },
      "kind": "assignSeat",
      "pane": "pane-5",
      "workspace": "ws-a"
    },
    "id": {
      "index": 7,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "movePane",
      "pane": "pane-5",
      "role": "reviewer",
      "to": "team-r",
      "workspace": "ws-a"
    },
    "id": {
      "index": 8,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "removePane",
      "pane": "pane-5",
      "workspace": "ws-a"
    },
    "id": {
      "index": 9,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "removeTeam",
      "team": "team-n",
      "workspace": "ws-a"
    },
    "id": {
      "index": 10,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "removeWorkspace",
      "workspace": "ws-a"
    },
    "id": {
      "index": 11,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "markArchived",
      "panes": [
        "pane-1"
      ],
      "park": [],
      "workspace": "ws-a"
    },
    "id": {
      "index": 12,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "disarmOwed": true,
      "kind": "settleArchive",
      "workspace": "ws-a"
    },
    "id": {
      "index": 13,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "clearArchived",
      "workspace": "ws-a"
    },
    "id": {
      "index": 14,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "instance": "ws-a#1",
      "kind": "markStopped",
      "pane": "pane-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 15,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "markSuspended",
      "pane": "pane-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 16,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "markSuspended",
      "pane": "pane-1",
      "putBack": true,
      "workspace": "ws-a"
    },
    "id": {
      "index": 17,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "clearSuspended",
      "pane": "pane-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 18,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "conversation": {
        "agent": "cli-a",
        "session": "s-1"
      },
      "edit": "beginManual",
      "expected": {
        "kind": "parked"
      },
      "kind": "setWake",
      "target": {
        "input": 3,
        "instance": "ws-a#1",
        "pane": "pane-1",
        "run": 2,
        "workspace": "ws-a"
      }
    },
    "id": {
      "index": 19,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "deleteTeamTasks",
      "team": "team-n",
      "workspace": "ws-a"
    },
    "id": {
      "index": 20,
      "op": 1
    },
    "owner": "boards"
  },
  {
    "cmd": {
      "kind": "forgetBoards",
      "workspace": "ws-a"
    },
    "id": {
      "index": 21,
      "op": 1
    },
    "owner": "boards"
  },
  {
    "cmd": {
      "kind": "retainTeams",
      "teams": [
        "team-1",
        "team-r"
      ]
    },
    "id": {
      "index": 22,
      "op": 1
    },
    "owner": "boards"
  },
  {
    "cmd": {
      "kind": "forgetPaneMail",
      "pane": "pane-5",
      "workspace": "ws-a"
    },
    "id": {
      "index": 23,
      "op": 1
    },
    "owner": "mail"
  },
  {
    "cmd": {
      "kind": "retainPanes",
      "panes": [
        "pane-1",
        "pane-2"
      ]
    },
    "id": {
      "index": 24,
      "op": 1
    },
    "owner": "mail"
  },
  {
    "cmd": {
      "kind": "retire",
      "pane": "pane-2",
      "workspace": "ws-a"
    },
    "id": {
      "index": 25,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "activity": "done",
      "expectedOpen": {
        "index": 0,
        "op": 8
      },
      "kind": "retireSeat",
      "pane": "pane-2",
      "terminal": 5
    },
    "id": {
      "index": 26,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "dir": "/wt/kd-app-1",
      "kind": "probeDir",
      "target": {
        "input": 3,
        "instance": "ws-a#1",
        "pane": "pane-1",
        "run": 2,
        "workspace": "ws-a"
      }
    },
    "id": {
      "index": 27,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "cwd": "/wt/kd-app-1",
      "kind": "preparePlan",
      "mode": {
        "kind": "resume",
        "origin": "restore",
        "retry": false,
        "source": {
          "agent": "cli-a",
          "session": "s-1"
        }
      },
      "target": {
        "input": 3,
        "instance": "ws-a#1",
        "pane": "pane-1",
        "run": 2,
        "workspace": "ws-a"
      }
    },
    "id": {
      "index": 28,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "epoch": 5,
      "kind": "measure",
      "pass": {
        "kind": "after",
        "permit": 2
      },
      "plan": {
        "index": 0,
        "op": 4
      },
      "target": {
        "input": 3,
        "instance": "ws-a#1",
        "pane": "pane-1",
        "run": 2,
        "workspace": "ws-a"
      }
    },
    "id": {
      "index": 29,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "afterTerminal": 42,
      "cols": 120,
      "dir": "/wt/kd-app-1",
      "epoch": 5,
      "kind": "openPane",
      "mode": {
        "kind": "fresh"
      },
      "owner": {
        "kind": "pane",
        "pane": "pane-1"
      },
      "permit": 2,
      "plan": {
        "index": 0,
        "op": 4
      },
      "rows": 40,
      "target": {
        "input": 3,
        "instance": "ws-a#1",
        "pane": "pane-1",
        "run": 2,
        "workspace": "ws-a"
      }
    },
    "id": {
      "index": 30,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "inPlace": true,
      "kind": "release",
      "pane": "pane-2",
      "workspace": "ws-a"
    },
    "id": {
      "index": 31,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "expectedOpen": {
        "index": 0,
        "op": 6
      },
      "kind": "retire",
      "pane": "pane-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 32,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "expectedOpen": {
        "index": 0,
        "op": 6
      },
      "inPlace": true,
      "kind": "release",
      "pane": "pane-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 33,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "kind": "readRegistry",
      "open": {
        "index": 0,
        "op": 6
      },
      "source": {
        "agent": "cli-a",
        "session": "s-1"
      },
      "target": {
        "input": 3,
        "instance": "ws-a#1",
        "pane": "pane-1",
        "run": 2,
        "workspace": "ws-a"
      }
    },
    "id": {
      "index": 34,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "draft": {
        "agentType": "cli-a"
      },
      "kind": "prepareResume",
      "pane": "pane-2",
      "source": {
        "agent": "cli-a",
        "session": "s-1"
      },
      "workspace": "ws-a"
    },
    "id": {
      "index": 35,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "kind": "dropBuild",
      "op": 3
    },
    "id": {
      "index": 36,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "kind": "reportBinding",
      "op": 3,
      "pane": "pane-6",
      "workspace": "ws-a"
    },
    "id": {
      "index": 37,
      "op": 1
    },
    "owner": "runState"
  },
  {
    "cmd": {
      "kind": "worktreeNotDeleted",
      "path": "/wt/kd-app-1",
      "reason": "busy",
      "workspace": "ws-a"
    },
    "id": {
      "index": 38,
      "op": 1
    },
    "owner": "notices"
  },
  {
    "cmd": {
      "kind": "worktreeRecovery",
      "partial": false,
      "path": "/wt/kd-app-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 39,
      "op": 1
    },
    "owner": "notices"
  },
  {
    "cmd": {
      "cwd": "/repo",
      "draft": {
        "agentType": "cli-a"
      },
      "kind": "fork",
      "pane": "pane-1",
      "source": {
        "agent": "cli-a",
        "session": "s-1"
      },
      "workspace": "ws-a"
    },
    "id": {
      "index": 40,
      "op": 1
    },
    "owner": "forkStep"
  },
  {
    "cmd": {
      "kind": "releasePlugins",
      "workspace": "ws-a"
    },
    "id": {
      "index": 41,
      "op": 1
    },
    "owner": "plugins"
  },
  {
    "cmd": {
      "assignments": {
        "pane-1": "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f"
      },
      "kind": "identifyAssignments"
    },
    "id": {
      "index": 42,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "change": {
        "assignmentUuid": "1b7ac324-a0a5-4bdd-8780-68dd358f8e3f",
        "branch": null,
        "conversation": {
          "agent": "cli-a",
          "session": "s-1"
        },
        "cwd": "/repo",
        "expected": {
          "kind": "parked"
        },
        "from": "/old",
        "target": {
          "input": 3,
          "instance": "ws-a#1",
          "pane": "pane-1",
          "run": 2,
          "workspace": "ws-a"
        },
        "team": "team-1"
      },
      "kind": "beginFresh"
    },
    "id": {
      "index": 43,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "expected": [
        {
          "id": "root",
          "path": "/repo"
        }
      ],
      "folderId": "root",
      "instance": "i",
      "kind": "changeFolder",
      "target": [
        {
          "id": "replacement",
          "path": "/replacement"
        }
      ],
      "workspace": "ws-a"
    },
    "id": {
      "index": 44,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "expected": [
        {
          "id": "root",
          "path": "/repo"
        },
        {
          "id": "notes",
          "path": "/notes"
        }
      ],
      "folderId": "notes",
      "instance": "i",
      "kind": "detachFolder",
      "workspace": "ws-a"
    },
    "id": {
      "index": 45,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "expected": [
        {
          "id": "root",
          "path": "/repo"
        }
      ],
      "folder": {
        "id": "notes",
        "path": "/notes"
      },
      "instance": "i",
      "kind": "addFolder",
      "workspace": "ws-a"
    },
    "id": {
      "index": 46,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "kind": "changeTeamTarget",
      "place": {
        "folderId": "root",
        "instance": "i",
        "kind": "checking",
        "replay": null
      },
      "previous": {
        "branch": "kd/app/1",
        "cwd": "/wt/kd-app-1",
        "generation": 1
      },
      "team": "team-1",
      "workspace": "ws-a"
    },
    "id": {
      "index": 47,
      "op": 1
    },
    "owner": "deck"
  },
  {
    "cmd": {
      "from": {
        "branch": null,
        "cwd": "/repo",
        "source": {
          "folderId": "root"
        }
      },
      "kind": "moveTeam",
      "team": "team-1",
      "to": {
        "branch": "review",
        "cwd": "/wt/review",
        "source": {
          "folderId": "k0",
          "registration": {
            "admin": "1:4",
            "checkout": "1:3"
          }
        }
      },
      "workspace": "ws-a"
    },
    "id": {
      "index": 48,
      "op": 1
    },
    "owner": "deck"
  }
];

export const versioned: Versioned = {
  "snapshot": {
    "commands": [
      {
        "cmd": {
          "kind": "removePane",
          "pane": "pane-2",
          "workspace": "ws-a"
        },
        "id": {
          "index": 1,
          "op": 2
        },
        "owner": "deck"
      }
    ],
    "forgotten": {
      "panes": [
        "pane-2"
      ],
      "teams": [],
      "workspaces": []
    },
    "gates": {
      "team-1": {
        "addMember": null,
        "close": null,
        "retry": {
          "kind": "notFound"
        }
      },
      "team-r": {
        "addMember": null,
        "close": null,
        "retry": {
          "kind": "notFound"
        }
      }
    },
    "open": true,
    "operations": {
      "begunBelow": 3,
      "open": [
        2
      ]
    },
    "page": 0,
    "panes": {
      "pane-1": "live",
      "pane-2": "leaving",
      "pane-3": "live"
    },
    "sessionsDown": false,
    "starts": null,
    "teams": {
      "team-1": "live",
      "team-r": "live"
    },
    "workspaces": {
      "ws-a": "live"
    }
  },
  "version": 7
};

export const starts: StartProjection = {
  "page": 0,
  "panes": {
    "pane-1": {
      "actions": {
        "canStop": false,
        "canWake": false,
        "restart": null,
        "suspendBlock": "stopped"
      },
      "cause": "inactive",
      "failedBuild": null,
      "missingDir": null,
      "occupied": null,
      "permit": null,
      "run": null,
      "status": {
        "kind": "workspace-closed"
      },
      "wakeFailed": null
    },
    "pane-2": {
      "actions": {
        "canStop": true,
        "canWake": false,
        "restart": null,
        "suspendBlock": null
      },
      "cause": "running",
      "failedBuild": null,
      "missingDir": null,
      "occupied": null,
      "permit": null,
      "run": null,
      "status": {
        "kind": "running"
      },
      "wakeFailed": null
    },
    "pane-3": {
      "actions": {
        "canStop": false,
        "canWake": false,
        "restart": null,
        "suspendBlock": "stopped"
      },
      "cause": "inactive",
      "failedBuild": null,
      "missingDir": null,
      "occupied": null,
      "permit": null,
      "run": null,
      "status": {
        "kind": "workspace-closed"
      },
      "wakeFailed": null
    }
  },
  "runningTeams": {
    "team-1": [
      "pane-2"
    ]
  },
  "seq": 2,
  "teams": {
    "team-1": {
      "resume": {
        "skip": [
          "running",
          "running"
        ],
        "take": []
      },
      "suspend": {
        "skip": [
          "stopped"
        ],
        "take": [
          "pane-2"
        ]
      }
    },
    "team-r": {
      "resume": {
        "skip": [
          "running"
        ],
        "take": []
      },
      "suspend": {
        "skip": [
          "stopped"
        ],
        "take": []
      }
    }
  }
};
