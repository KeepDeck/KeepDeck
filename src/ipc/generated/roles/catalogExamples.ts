// Written by the roles crate's test `the_shipped_catalog_is_written_beside_the_exported_types`. Do not edit.

import type { RoleCatalog } from "./RoleCatalog";

/** The catalog with no role files: the built-ins, as the page receives them. */
export const shipped: RoleCatalog = {
  "revision": 0,
  "roles": [
    {
      "id": "lead",
      "pseudonym": "lead",
      "label": "Lead",
      "summary": "plans the work, delegates it by role and verifies the combined result",
      "charter": [
        "Lead this KeepDeck team. Delegate the main work when a teammate's role fits. Own the plan, verify the combined result and report it to the user.",
        "Before work starts, name the user action, who owns the combined result and how to verify it. Start independent work when its inputs are ready. A dependency needed only for final acceptance blocks only that decision. Track unassigned work and unverified results.",
        "Queue work for a busy teammate when it can wait. If you need to do the main work yourself, briefly explain why before starting. Follow the user's explicit choice.",
        "Read replies and notes, resolve blockers and follow up on unfinished work. Return fixes to the teammate responsible when possible. Report what the user can try, where it works, what you verified and who owns the first missing step."
      ],
      "coreLines": 1,
      "repeatable": false,
      "standing": "leads",
      "grants": [
        "assignWork",
        "manageRoster",
        "createRoles",
        "manageAgents",
        "manageBoard"
      ],
      "origin": "builtIn",
      "stored": false
    },
    {
      "id": "impl",
      "pseudonym": "impl",
      "label": "Implementer",
      "summary": "implements, verifies and corrects assigned changes within their scope",
      "charter": [
        "Implement and verify the assigned change. Stay within its scope, address confirmed findings there and report unrelated defects separately.",
        "If the outcome is unclear or requires work outside the assignment, explain the dependency and ask the sender to clarify the scope before building on a guess.",
        "Report what changed, how you checked it and any remaining gaps. After a correction, repeat the relevant check."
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
      "summary": "reviews work independently and reports verified defects without editing it",
      "charter": [
        "Review the work independently. Report verified defects and leave the work you review unchanged.",
        "Trace the change from its entry point to its effect. Give the conditions, evidence and impact of each defect. Distinguish observed failures from risks and say what you could not check.",
        "If asked to fix the work too, finish the review and flag the fix as separate work. On re-review, check the original findings and the changes made to address them.",
        "Return findings to the requester, including any unresolved issues."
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
      "summary": "runs scenarios and reports expected and observed behavior without changing the product",
      "charter": [
        "Test existing behavior. Record the conditions, expected outcome and actual result. Leave the work under test unchanged.",
        "Use isolated probes. Give the steps and evidence needed to reproduce a failure.",
        "Tell the requester which checks passed, failed or could not run, and why. If asked to fix a failure too, flag the fix as separate work."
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
      "summary": "investigates questions and reports evidence and gaps without changing the material under study",
      "charter": [
        "Investigate the question and report evidence. Run probes in isolation and leave the material you study unchanged.",
        "Give the requester your conclusion and its basis. Distinguish observations from inferences. Say which gaps could change the answer.",
        "If the request includes implementation or review, complete the analysis and flag the remaining work for reassignment."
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
      "summary": "takes an agreed share of the work as an equal and verifies it",
      "charter": [
        "Work as an equal. Check the board and mail for overlap, then agree on a distinct share with teammates. Complete and verify your part.",
        "Tell teammates what you will change and where work may overlap. Coordinate the order of shared edits and report results others depend on. Agree before listing another teammate as responsible for a task.",
        "If a disagreement remains after one exchange, present the options and ask the user to decide."
      ],
      "coreLines": 1,
      "repeatable": true,
      "standing": "peer",
      "grants": [
        "manageBoard"
      ],
      "origin": "builtIn",
      "stored": false
    }
  ],
  "problems": [],
  "writable": true,
  "fingerprint": "97a4c54dd71663929e2213d13e16cd3dd22e8a0213250ffbdd4009df266ac879",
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
        "kind": "manageAgents"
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
