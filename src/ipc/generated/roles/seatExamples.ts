// Written by the roles crate's test `the_seat_examples_are_written_beside_the_exported_types`. Do not edit.

import type { Grants } from "./Grants";
import type { Role } from "./Role";
import type { Seat } from "./Seat";

/** The catalog the examples are read against: the built-ins, a repeatable role whose id holds a dash and runs the board, a working role held once that hands out work, and a head of the user's own that does both. */
export const seatCatalog: Role[] = [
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
  },
  {
    "id": "chief",
    "pseudonym": "lead",
    "label": "Chief",
    "summary": "runs it",
    "charter": [
      "You RUN it."
    ],
    "coreLines": 0,
    "repeatable": false,
    "standing": "leads",
    "grants": [
      "assignWork",
      "manageBoard"
    ],
    "origin": "own",
    "stored": true
  },
  {
    "id": "deep-reviewer",
    "pseudonym": "reviewer",
    "label": "Deep",
    "summary": "reads deeply",
    "charter": [
      "You READ."
    ],
    "coreLines": 0,
    "repeatable": true,
    "standing": "reports",
    "grants": [
      "manageBoard"
    ],
    "origin": "own",
    "stored": true
  },
  {
    "id": "docs-tools",
    "pseudonym": "docs-tools",
    "label": "Docs",
    "summary": "writes",
    "charter": [
      "You WRITE."
    ],
    "coreLines": 0,
    "repeatable": true,
    "standing": "reports",
    "grants": [
      "manageBoard"
    ],
    "origin": "own",
    "stored": true
  },
  {
    "id": "scribe",
    "pseudonym": "scribe",
    "label": "Scribe",
    "summary": "keeps notes",
    "charter": [
      "You NOTE."
    ],
    "coreLines": 0,
    "repeatable": false,
    "standing": "reports",
    "grants": [
      "assignWork"
    ],
    "origin": "own",
    "stored": true
  }
];

/** The address of a team's head. */
export const seatHead = "lead";

/** Each seat as spelled, the role Rust reads on it and what that role grants — none for a seat the catalog cannot account for. */
export const seatExamples: { seat: Seat; role: string | null; grants: Grants }[] = [
  {
    "grants": [
      "assignWork",
      "manageRoster",
      "createRoles",
      "spawnAgents",
      "manageBoard"
    ],
    "role": "lead",
    "seat": {
      "address": "lead",
      "roleId": null
    }
  },
  {
    "grants": [
      "assignWork",
      "manageRoster",
      "createRoles",
      "spawnAgents",
      "manageBoard"
    ],
    "role": "lead",
    "seat": {
      "address": " Lead ",
      "roleId": null
    }
  },
  {
    "grants": [
      "assignWork",
      "manageRoster",
      "createRoles",
      "spawnAgents",
      "manageBoard"
    ],
    "role": "lead",
    "seat": {
      "address": "LEAD",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "impl-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "IMPL-2 ",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "impl-01",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "impl-0",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "impl -1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "impl-99999999999999999999",
      "roleId": null
    }
  },
  {
    "grants": [
      "spawnAgents",
      "manageBoard"
    ],
    "role": "peer",
    "seat": {
      "address": "peer-3",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "docs-tools",
      "roleId": null
    }
  },
  {
    "grants": [
      "manageBoard"
    ],
    "role": "docs-tools",
    "seat": {
      "address": "docs-tools-3",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "wizard-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "gone-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl-",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl 1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl- 1",
      "roleId": null
    }
  },
  {
    "grants": [
      "spawnAgents",
      "manageBoard"
    ],
    "role": "peer",
    "seat": {
      "address": "peer\n-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "impl",
    "seat": {
      "address": "impl﻿-1",
      "roleId": null
    }
  },
  {
    "grants": [
      "assignWork",
      "manageRoster",
      "createRoles",
      "spawnAgents",
      "manageBoard"
    ],
    "role": "lead",
    "seat": {
      "address": "﻿lead",
      "roleId": null
    }
  },
  {
    "grants": [
      "assignWork",
      "manageRoster",
      "createRoles",
      "spawnAgents",
      "manageBoard"
    ],
    "role": "lead",
    "seat": {
      "address": " lead\t",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "chief",
      "roleId": null
    }
  },
  {
    "grants": [
      "assignWork"
    ],
    "role": "scribe",
    "seat": {
      "address": "scribe",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "scribe-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": "reviewer",
    "seat": {
      "address": "reviewer-2",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "deep-reviewer-1",
      "roleId": null
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "deep-reviewer",
      "roleId": null
    }
  },
  {
    "grants": [
      "assignWork",
      "manageBoard"
    ],
    "role": "chief",
    "seat": {
      "address": "lead",
      "roleId": "chief"
    }
  },
  {
    "grants": [
      "assignWork",
      "manageBoard"
    ],
    "role": "chief",
    "seat": {
      "address": " LEAD ",
      "roleId": " Chief "
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead",
      "roleId": "lead"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead",
      "roleId": "gone"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead",
      "roleId": "impl"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead",
      "roleId": "scribe"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "lead-2",
      "roleId": "chief"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl-2",
      "roleId": "chief"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "reviewer-2",
      "roleId": "impl"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl-2",
      "roleId": "impl"
    }
  },
  {
    "grants": [
      "manageBoard"
    ],
    "role": "deep-reviewer",
    "seat": {
      "address": "reviewer-2",
      "roleId": "deep-reviewer"
    }
  },
  {
    "grants": [
      "manageBoard"
    ],
    "role": "deep-reviewer",
    "seat": {
      "address": " Reviewer-7 ",
      "roleId": " Deep-Reviewer "
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "reviewer",
      "roleId": "deep-reviewer"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "deep-reviewer-1",
      "roleId": "deep-reviewer"
    }
  },
  {
    "grants": [],
    "role": null,
    "seat": {
      "address": "impl-2",
      "roleId": "deep-reviewer"
    }
  }
];
