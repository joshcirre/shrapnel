// Page on the fifth error and every error after that.
export function shouldPage(errors) {
  return errors >= 5;
}
