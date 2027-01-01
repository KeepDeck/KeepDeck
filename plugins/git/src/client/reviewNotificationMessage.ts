const messageByteLimit = 4096;

export function notificationText(message: string) {
  // Match the host’s Unicode whitespace check while preserving the original text.
  return /^\p{White_Space}*$/u.test(message) ? undefined : message;
}

export function notificationTextFits(message: string) {
  return message.length <= messageByteLimit && new TextEncoder().encode(message).length <= messageByteLimit;
}

export const notificationTextError = "Use 4096 bytes or fewer.";

export type NotificationText = { text: string; tooLong: boolean };
export const emptyNotificationText: NotificationText = { text: "", tooLong: false };

export function editNotificationText(previous: NotificationText, text: string): NotificationText {
  return notificationTextFits(text) ? { text, tooLong: false } : { text: previous.text, tooLong: true };
}
