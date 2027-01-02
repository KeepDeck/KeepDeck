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
      "manageAgents",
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
      "manageAgents",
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
      "manageAgents",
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
      "manageAgents",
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
      "manageAgents",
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
