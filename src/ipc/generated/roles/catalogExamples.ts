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
    }
  ],
  "problems": [],
  "writable": true,
  "fingerprint": "4d33a26c7d7b67a0de7703a4298ed75e33c37b5c5239d5bee7775c72986bbb08",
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
  ]
};
