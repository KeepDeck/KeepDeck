/**
 * Every unit test reads roles as the app does once its first catalog is in:
 * the catalog KeepDeck ships, as `keepdeck-roles` writes it beside its
 * exported types — so the built-ins are kept once, in Rust, and no test
 * carries a copy. Set here (the vitest setup file, vite.config.ts); a test
 * that needs another catalog configures it, and puts this one back.
 */
import { configureRoleCatalog } from "./domain/mail/roles";
import { shipped } from "./ipc/generated/roles/catalogExamples";

configureRoleCatalog(shipped.roles, shipped.head);
