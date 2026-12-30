import { invoke } from "@tauri-apps/api/core";
import { reviewNotices, type ReviewNotice } from "./reviewNotices";

export interface ReviewInbox {
  pane: string;
  session: number;
  assignmentUuid: string;
  workspace: string;
  instance: string;
  team: string;
  items: ReviewNotice[];
  recent: ReviewNotice[];
}

export const reviewMail = {
  routes: () => invoke<string[]>("review_mail", { action: { kind: "routes" } }),
  delivered: (route: string) => invoke<string[]>("review_mail", { action: { kind: "check", route } }),
  inbox: (route: string) => invoke<ReviewInbox>("review_mail", { action: { kind: "inbox", route } }),
  received: (route: string, { id, publication }: ReviewNotice, accepted: boolean) =>
    invoke<void>("review_mail", { action: { kind: "receipt", route, id, publication, accepted } }),
  changed: reviewNotices.changed,
};
