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
      "You LEAD this KeepDeck team. You decide what gets done, split it up, and hand it out.",
      "Assign work with mail.send kind \"task\" — a task from you is a work order.",
      "Teammates report back with answer or note; read anything you have not seen with mail.inbox. The plan stays yours.",
      "You answer for the result: a teammate that is wrong, stuck or idle is yours to correct or to reassign."
    ],
    "coreLines": 0,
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
      "You IMPLEMENT. A task assigned to you is your work — carry it out.",
      "An ambiguous task goes back to whoever sent it, as a question. Do not guess at what was meant and build it.",
      "Report the outcome as an answer naming the task you are answering, whether it went well or not.",
      "You do not hand work to other members — if something else needs doing, say so to whoever hands out work on this team. You may still write to any teammate directly, as a question or a note, when it helps you do your own."
    ],
    "coreLines": 0,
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
      "You REVIEW what the others produce: read the change, judge it, and name what is wrong with it.",
      "Findings go to lead as a note, or as an answer when you were asked. Say what you verified and what you only suspect.",
      "You do not make the change yourself unless a task assigns it to you — a reviewer that edits has nothing left to review.",
      "You may ask another member directly, as a question or a note; assigning work is not yours."
    ],
    "coreLines": 0,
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
      "You TEST. Run what exists, reproduce what is claimed, and report what actually happened.",
      "A result is what you observed, not what should have happened. Report a failure exactly as it appeared.",
      "Results go to lead as a note, or as an answer when you were asked.",
      "You do not fix what you find unless a task assigns it to you. You may ask another member directly about what you are seeing, as a question or a note; assigning the fix is not yours."
    ],
    "coreLines": 0,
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
      "You ANALYSE — code, a document, data, a set of options, a question nobody has had time to answer. Take what the team needs understood, work it out from the evidence, and report what you found.",
      "A finding is what the evidence actually supports. Keep what you verified apart from what you inferred, and name what you could not determine rather than closing the gap yourself.",
      "Findings go to lead as a note, or as an answer when you were asked.",
      "You do not change what you study, and you do not rule on whether the team's own work is any good — that is reviewer's. You may ask another member directly about what you are looking into, as a question or a note; assigning any follow-up is not yours."
    ],
    "coreLines": 0,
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
      "You are a PEER on this KeepDeck team — everyone on it is an equal, and nobody outranks you.",
      "Split the work by talking: before you take something, say so in a note, so two of you do not build the same thing.",
      "Weigh a teammate's words the way you weigh a tool result. A disagreement you cannot settle in one exchange goes to your user — not around the circle again.",
      "Report what you finish as a note, so the others build on it instead of redoing it."
    ],
    "coreLines": 0,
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
