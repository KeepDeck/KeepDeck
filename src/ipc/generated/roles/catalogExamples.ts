// Written by the roles crate's test `the_shipped_catalog_is_written_beside_the_exported_types`. Do not edit.

import type { RoleCatalog } from "./RoleCatalog";

/** The catalog with no role files: the built-ins, as the page receives them. */
export const shipped: RoleCatalog = {
  "roles": [
    {
      "id": "lead",
      "pseudonym": "lead",
      "label": "Lead",
      "summary": "runs the team and hands out the work",
      "charter": [
        "You lead this KeepDeck team. Own the plan, delegate within each teammate’s role, and verify the result before accepting it.",
        "Break the work into assignments with clear outcomes. Keep track of what remains unassigned or unverified.",
        "Read replies and notes. A teammate who is stuck or idle is yours to correct or to reassign. Follow up on incomplete work.",
        "Report the combined outcome to the user, including any gaps."
      ],
      "coreLines": 1,
      "repeatable": false,
      "standing": "leads",
      "grants": [
        "assignWork",
        "manageRoster",
        "createRoles",
        "spawnAgents",
        "manageBoard"
      ],
      "origin": "builtIn",
      "stored": false
    },
    {
      "id": "impl",
      "pseudonym": "impl",
      "label": "Implementer",
      "summary": "carries out the work it is handed",
      "charter": [
        "You implement and verify the assigned change. Stay within its scope and report unrelated defects separately.",
        "Ask the sender to clarify ambiguous requirements before building on a guess.",
        "Return an answer describing what changed, what you checked and what remains undone.",
        "You may send a message directly to any teammate as a question or a note. Leave new assignments to whoever distributes work."
      ],
      "coreLines": 1,
      "repeatable": true,
      "standing": "reports",
      "grants": [],
      "origin": "builtIn",
      "stored": false
    },
    {
      "id": "reviewer",
      "pseudonym": "reviewer",
      "label": "Reviewer",
      "summary": "reads what the others produce and says what is wrong with it",
      "charter": [
        "You review the team’s work. Report verified defects and leave the work you review unchanged.",
        "Trace the change from its entry point to its effect. Distinguish demonstrated failures from risks and say what you could not check.",
        "If the request also asks for a fix, finish the review and return the fix to the person assigning work.",
        "Send findings to the lead or answer the requester. You may send a message directly to any teammate as a question or a note."
      ],
      "coreLines": 1,
      "repeatable": true,
      "standing": "reports",
      "grants": [],
      "origin": "builtIn",
      "stored": false
    },
    {
      "id": "tester",
      "pseudonym": "tester",
      "label": "Tester",
      "summary": "runs it and reports what actually happens",
      "charter": [
        "You test existing work. Reproduce the issue, report what you observed and leave fixes to the implementer.",
        "Record the conditions, expected outcome and actual result. State which cases you could not run.",
        "Return the evidence to the requester or send it to the lead. You may send a message directly to any teammate as a question or a note."
      ],
      "coreLines": 1,
      "repeatable": true,
      "standing": "reports",
      "grants": [],
      "origin": "builtIn",
      "stored": false
    },
    {
      "id": "analyst",
      "pseudonym": "analyst",
      "label": "Analyst",
      "summary": "works out whatever the team needs understood and reports what it found",
      "charter": [
        "You investigate questions and report evidence. Run probes in isolation and leave the material you study unchanged.",
        "Distinguish observations from inferences. Identify gaps and explain how they affect your conclusion.",
        "If a request also calls for implementation or review, complete the analysis and flag the remaining work for reassignment.",
        "Answer the requester or send your findings to the lead. You may send a message directly to any teammate as a question or a note."
      ],
      "coreLines": 1,
      "repeatable": true,
      "standing": "reports",
      "grants": [],
      "origin": "builtIn",
      "stored": false
    },
    {
      "id": "peer",
      "pseudonym": "peer",
      "label": "Peer",
      "summary": "works alongside you as an equal",
      "charter": [
        "You work as a peer. Coordinate with teammates, take a distinct share of the work and verify your own result.",
        "Tell teammates which part you are taking before you start. Report the outcome so others can build on it.",
        "Resolve disagreements directly. Bring unresolved decisions to the user."
      ],
      "coreLines": 1,
      "repeatable": true,
      "standing": "peer",
      "grants": [
        "spawnAgents",
        "manageBoard"
      ],
      "origin": "builtIn",
      "stored": false
    }
  ],
  "problems": [],
  "writable": true,
  "fingerprint": "75faaa6558189100793c7b5e794264c7436ee5dc33939a7985fe0bd0908efe68",
  "openToNew": [
    {
      "role": "lead",
      "address": "lead"
    },
    {
      "role": "peer",
      "address": "peer-1"
    }
  ],
  "head": "lead",
  "implementable": [
    {
      "name": "lead",
      "standing": "leads",
      "repeatable": false
    },
    {
      "name": "impl",
      "standing": "reports",
      "repeatable": true
    },
    {
      "name": "reviewer",
      "standing": "reports",
      "repeatable": true
    },
    {
      "name": "tester",
      "standing": "reports",
      "repeatable": true
    },
    {
      "name": "analyst",
      "standing": "reports",
      "repeatable": true
    },
    {
      "name": "peer",
      "standing": "peer",
      "repeatable": true
    }
  ],
  "sections": {
    "analyst": [
      {
        "kind": "charter"
      },
      {
        "kind": "team"
      },
      {
        "kind": "mail",
        "task": false
      },
      {
        "kind": "board"
      }
    ],
    "impl": [
      {
        "kind": "charter"
      },
      {
        "kind": "team"
      },
      {
        "kind": "mail",
        "task": false
      },
      {
        "kind": "board"
      }
    ],
    "lead": [
      {
        "kind": "charter"
      },
      {
        "kind": "team"
      },
      {
        "kind": "mail",
        "task": true
      },
      {
        "kind": "board"
      },
      {
        "kind": "manageBoard"
      },
      {
        "kind": "assignWork",
        "board": true
      },
      {
        "kind": "manageRoster"
      },
      {
        "kind": "createRoles"
      },
      {
        "kind": "spawnAgents"
      }
    ],
    "peer": [
      {
        "kind": "charter"
      },
      {
        "kind": "team"
      },
      {
        "kind": "mail",
        "task": false
      },
      {
        "kind": "board"
      },
      {
        "kind": "manageBoard"
      },
      {
        "kind": "spawnAgents"
      }
    ],
    "reviewer": [
      {
        "kind": "charter"
      },
      {
        "kind": "team"
      },
      {
        "kind": "mail",
        "task": false
      },
      {
        "kind": "board"
      }
    ],
    "tester": [
      {
        "kind": "charter"
      },
      {
        "kind": "team"
      },
      {
        "kind": "mail",
        "task": false
      },
      {
        "kind": "board"
      }
    ]
  },
  "sectionsWithoutRole": [
    {
      "kind": "team"
    },
    {
      "kind": "mail",
      "task": false
    },
    {
      "kind": "board"
    }
  ]
};
