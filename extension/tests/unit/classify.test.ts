import { describe, expect, test } from "bun:test";
import { classify, otpScore, usernameScore, type FieldInfo, type GroupInfo } from "../../src/content/classify";
import { normalize } from "../../src/content/words";

const f = (o: Partial<FieldInfo>): FieldInfo => ({
  type: "text",
  autocomplete: "",
  hints: "",
  inputmode: "",
  maxLength: -1,
  wasPassword: false,
  visible: true,
  ...o,
});

const pw = (o: Partial<FieldInfo> = {}) => f({ type: "password", ...o });
const group = (fields: FieldInfo[], text = ""): GroupInfo => ({ fields, text });

describe("normalize", () => {
  test("drops accents, splits camelCase and punctuation", () => {
    expect(normalize("Nome de Usuário")).toBe("nome de usuario");
    expect(normalize("loginEmail")).toBe("login email");
    expect(normalize("user_name-field")).toBe("user name field");
    expect(normalize("Contraseña")).toBe("contrasena");
  });
});

describe("login forms", () => {
  test("username and password", () => {
    const r = classify(group([f({ hints: "email" }), pw()], "Sign in"));
    expect(r.kind).toBe("login");
    expect(r.roles).toEqual(["username", "current"]);
  });

  test("a plain text field before the password is the username", () => {
    const r = classify(group([f({ hints: "" }), pw()]));
    expect(r.roles).toEqual(["username", "current"]);
  });

  test("Portuguese labels", () => {
    const r = classify(group([f({ hints: "CPF ou e-mail" }), pw({ hints: "Senha" })], "Entrar"));
    expect(r.kind).toBe("login");
    expect(r.roles).toEqual(["username", "current"]);
  });

  test("a revealed password still counts as a password", () => {
    const r = classify(group([f({ hints: "Usuário" }), f({ type: "text", wasPassword: true, hints: "senha" })], "Acessar"));
    expect(r.roles).toEqual(["username", "current"]);
  });

  test("autocomplete wins over hints", () => {
    const r = classify(group([f({ autocomplete: "username", hints: "x" }), pw({ autocomplete: "current-password" })]));
    expect(r.roles).toEqual(["username", "current"]);
  });

  test("a field after the password is not the username", () => {
    const r = classify(group([pw(), f({ hints: "captcha" })]));
    expect(r.roles).toEqual(["current", null]);
  });

  test("hidden password fields are ignored when a visible one exists", () => {
    const r = classify(group([f({ hints: "email" }), pw({ visible: false }), pw()]));
    expect(r.kind).toBe("login");
    expect(r.roles).toEqual(["username", null, "current"]);
  });
});

describe("two-step logins", () => {
  test("a lone email with Next is a username step", () => {
    const r = classify(group([f({ type: "email", autocomplete: "username" })], "Next"));
    expect(r.kind).toBe("username");
    expect(r.roles).toEqual(["username"]);
  });

  test("Portuguese: Próximo", () => {
    const r = classify(group([f({ hints: "E-mail ou telefone" })], "Próximo"));
    expect(r.kind).toBe("username");
  });

  test("a password-only step", () => {
    const r = classify(group([pw({ autocomplete: "current-password" })], "Continue"));
    expect(r.kind).toBe("login");
    expect(r.roles).toEqual(["current"]);
  });

  test("newsletters and search boxes are not logins", () => {
    expect(classify(group([f({ type: "email", hints: "email" })], "Subscribe to our newsletter")).kind).toBeNull();
    expect(classify(group([f({ hints: "Search" })], "Search")).kind).toBeNull();
    expect(classify(group([f({ hints: "q" })], "")).kind).toBeNull();
  });

  test("a vague single text field is left alone", () => {
    expect(classify(group([f({ hints: "comment" })], "Send")).kind).toBeNull();
  });
});

describe("signup and change password", () => {
  test("password and confirm is a signup", () => {
    const r = classify(group([f({ type: "email" }), pw({ hints: "password" }), pw({ hints: "confirm password" })], "Create account"));
    expect(r.kind).toBe("signup");
    expect(r.roles).toEqual(["username", "new", "confirm"]);
  });

  test("new-password autocomplete is a signup", () => {
    const r = classify(group([f({ autocomplete: "email" }), pw({ autocomplete: "new-password" })]));
    expect(r.kind).toBe("signup");
    expect(r.roles).toEqual(["username", "new"]);
  });

  test("names are not usernames in a signup", () => {
    const r = classify(group([f({ hints: "First name" }), f({ hints: "Last name" }), f({ type: "email", hints: "Email" }), pw({ autocomplete: "new-password" })], "Cadastre-se"));
    expect(r.roles).toEqual([null, null, "username", "new"]);
  });

  test("current, new and confirm is a change", () => {
    const r = classify(group([pw({ hints: "Senha atual" }), pw({ hints: "Nova senha" }), pw({ hints: "Confirme a nova senha" })], "Alterar senha"));
    expect(r.kind).toBe("change");
    expect(r.roles).toEqual(["current", "new", "confirm"]);
  });

  test("three unlabeled password fields are current, new, confirm", () => {
    const r = classify(group([pw(), pw(), pw()]));
    expect(r.kind).toBe("change");
    expect(r.roles).toEqual(["current", "new", "confirm"]);
  });

  test("a hidden username field is kept for a change form", () => {
    const r = classify(group([f({ autocomplete: "username", visible: false }), pw({ autocomplete: "current-password" }), pw({ autocomplete: "new-password" })]));
    expect(r.kind).toBe("change");
    expect(r.roles).toEqual(["username", "current", "new"]);
  });

  test("Spanish change text with two unlabeled fields", () => {
    const r = classify(group([pw(), pw()], "Cambiar contraseña"));
    expect(r.kind).toBe("change");
    expect(r.roles).toEqual(["current", "new"]);
  });
});

describe("one-time codes", () => {
  test("autocomplete one-time-code", () => {
    const r = classify(group([f({ autocomplete: "one-time-code", inputmode: "numeric", maxLength: 6 })]));
    expect(r.kind).toBe("otp");
    expect(r.roles).toEqual(["otp"]);
  });

  test("Portuguese code label", () => {
    expect(classify(group([f({ hints: "Código de verificação", inputmode: "numeric", maxLength: 6 })])).kind).toBe("otp");
  });

  test("six single-digit boxes", () => {
    const boxes = Array.from({ length: 6 }, () => f({ maxLength: 1, inputmode: "numeric" }));
    const r = classify(group(boxes));
    expect(r.kind).toBe("otp");
    expect(r.roles).toEqual(new Array(6).fill("otp-digit"));
  });

  test("coupon, postal and card codes are not one-time codes", () => {
    expect(otpScore(f({ hints: "Promo code", maxLength: 6 }))).toBe(0);
    expect(otpScore(f({ hints: "CEP", maxLength: 8, inputmode: "numeric" }))).toBe(0);
    expect(otpScore(f({ hints: "ZIP code", maxLength: 5 }))).toBe(0);
    expect(classify(group([f({ hints: "Gift card code" })], "Apply")).kind).toBeNull();
  });
});

describe("username score", () => {
  test("ranks strong signals first", () => {
    expect(usernameScore(f({ autocomplete: "username" }))).toBeGreaterThan(usernameScore(f({ type: "email" })));
    expect(usernameScore(f({ type: "email" }))).toBeGreaterThan(usernameScore(f({ hints: "login" })));
    expect(usernameScore(f({ autocomplete: "given-name" }))).toBe(0);
    expect(usernameScore(f({ autocomplete: "cc-number" }))).toBe(0);
    expect(usernameScore(pw())).toBe(0);
    expect(usernameScore(f({ autocomplete: "one-time-code" }))).toBe(0);
  });
});

describe("forms copied from real sites", () => {
  test("Google: the code step keeps the hidden email and password in the same form", () => {
    const r = classify(
      group(
        [
          f({ type: "email", autocomplete: "username webauthn", hints: "identifier identifierId Email or phone", visible: false }),
          pw({ autocomplete: "current-password", hints: "Passwd Enter your password", visible: false }),
          f({ type: "tel", autocomplete: "one-time-code", hints: "totpPin totpPin Enter code" }),
        ],
        "Sign in - Google Accounts 2-Step Verification Next",
      ),
    );
    expect(r.kind).toBe("otp");
    expect(r.roles).toEqual([null, null, "otp"]);
  });

  test("Microsoft: the password step still finds the hidden password when it is the only one", () => {
    const r = classify(group([f({ type: "email", autocomplete: "username", hints: "loginfmt i0116 Email, phone, or Skype" }), pw({ autocomplete: "current-password", visible: false })], "Sign in Next"));
    expect(r.kind).toBe("login");
    expect(r.roles).toEqual(["username", "current"]);
  });

  test("Amazon: \"Sign in or create account\" is still a sign in", () => {
    const r = classify(group([f({ type: "email", autocomplete: "username", hints: "email ap_email Enter mobile number or email" })], "Amazon Sign-In signIn Sign in or create account"));
    expect(r.kind).toBe("username");
  });

  test("a checkout's security code is not a one-time code", () => {
    const withAutocomplete = classify(
      group(
        [
          f({ autocomplete: "cc-name", hints: "ccname Name on card" }),
          f({ autocomplete: "cc-number", inputmode: "numeric", hints: "cardnumber Card number", maxLength: 19 }),
          f({ autocomplete: "cc-exp", hints: "exp-date Expiration (MM/YY)", maxLength: 5 }),
          f({ autocomplete: "cc-csc", inputmode: "numeric", hints: "security-code csc Security code", maxLength: 4 }),
        ],
        "Checkout payment Pay now",
      ),
    );
    expect(withAutocomplete.kind).toBeNull();
    const plain = classify(group([f({ inputmode: "numeric", hints: "number num Card number" }), f({ inputmode: "numeric", hints: "code sec Security code", maxLength: 4 })], "Add a card Save card"));
    expect(plain.kind).toBeNull();
  });

  test("a comment form with name and email is not a login", () => {
    const r = classify({ fields: [f({ autocomplete: "name", hints: "author author Name" }), f({ type: "email", autocomplete: "email", hints: "email email Email" })], text: "Hello world commentform Post Comment", textarea: true });
    expect(r.kind).toBeNull();
  });

  test("an admin editing another user's password is not a signup to save", () => {
    const r = classify({
      fields: [
        f({ hints: "first_name First Name" }),
        f({ type: "email", hints: "email Email (required)" }),
        f({ type: "url", hints: "url Website" }),
        pw({ autocomplete: "new-password", hints: "pass1 New Password" }),
      ],
      text: "Edit User marta your-profile Update User",
      textarea: true,
    });
    expect(r.kind).toBeNull();
    expect(r.roles.every((x) => x === null)).toBe(true);
  });

  test("an account page with a bio still changes the owner's own password", () => {
    const r = classify({ fields: [pw({ autocomplete: "current-password" }), pw({ autocomplete: "new-password" }), pw({ autocomplete: "new-password", hints: "confirm" })], text: "Settings Save", textarea: true });
    expect(r.kind).toBe("change");
  });
});

describe("card words", () => {
  test("a container with the class name card is not a payment form", () => {
    const r = classify(group([f({ type: "email", autocomplete: "username", hints: "e Email" })], "Sign in card Next Sign in"));
    expect(r.kind).toBe("username");
  });
});

/** A group as scan.ts describes it, with what the form says about itself. */
const form = (fields: FieldInfo[], o: Partial<GroupInfo> = {}): GroupInfo => ({ fields, text: `${o.own ?? ""} ${o.page ?? ""}`, main: true, ...o });

describe("how sure a signup is", () => {
  test("GitHub: a signup heading and a new-password field", () => {
    const r = classify(
      form([f({ type: "email", hints: "email user[email] Email*" }), pw({ autocomplete: "new-password" }), f({ hints: "login user[login] Username*" })], {
        own: "Sign up to GitHub Continue",
        page: "Join GitHub /signup",
        links: "Sign in",
      }),
    );
    expect(r.kind).toBe("signup");
    expect(r.sure).toBe(true);
    expect(r.emails).toEqual([0]);
  });

  test("a confirmation and a terms box add up; a new-password field alone does not", () => {
    expect(classify(form([f({ type: "email" }), pw(), pw({ hints: "Confirm password" })], { own: "Create account" })).sure).toBe(true);
    expect(classify(form([f({ type: "email" }), pw({ autocomplete: "new-password" })], { own: "Continue", checks: "I agree to the Terms of Service", page: "Register" })).sure).toBe(true);
    const lone = classify(form([f({ type: "email" }), pw({ autocomplete: "new-password" })], { own: "Continue" }));
    expect(lone.kind).toBe("signup");
    expect(lone.sure).toBe(false);
  });

  test("anything login-like, a footer, a checkout or a profile form vetoes it", () => {
    const fields = [f({ type: "email" }), pw({ autocomplete: "new-password" }), pw({ autocomplete: "new-password", hints: "confirm" })];
    expect(classify(form(fields, { own: "Create account", links: "Forgot password?" })).sure).toBe(false);
    expect(classify(form(fields, { own: "Create account", checks: "Remember me" })).sure).toBe(false);
    expect(classify(form(fields, { own: "Create account", aside: true })).sure).toBe(false);
    const shipping = [f({ autocomplete: "address-line1" }), f({ autocomplete: "postal-code" }), ...fields];
    expect(classify(form(shipping, { own: "Create account" })).sure).toBe(false);
  });

  test("a login form that marks its password new-password is still a login", () => {
    const r = classify(form([f({ type: "email" }), pw({ autocomplete: "new-password" })], { own: "Welcome back Sign in" }));
    expect(r.kind).toBe("login");
    expect(r.roles).toEqual(["username", "current"]);
    const forgot = classify(form([f({ type: "email" }), pw({ autocomplete: "new-password" })], { own: "Continue", links: "Forgot password?" }));
    expect(forgot.kind).toBe("login");
  });

  test("a confirmation of the address comes after the address itself", () => {
    const r = classify(form([f({ type: "email", hints: "Confirm email" }), f({ type: "email", hints: "Email" }), pw(), pw({ hints: "Confirm password" })], { own: "Register" }));
    expect(r.emails).toEqual([1, 0]);
  });
});

describe("a signup that asks for an address first", () => {
  test("Spotify: the address alone, under a signup heading", () => {
    const r = classify(form([f({ type: "email", autocomplete: "username", hints: "username Email address" })], { own: "Sign up to start listening Next", page: "Sign up - Spotify" }));
    expect(r.kind).toBe("signup");
    expect(r.sure).toBe(true);
    expect(r.roles).toEqual(["username"]);
  });

  test("a box beside the article, a newsletter, a login page, a footer: not a signup", () => {
    const email = [f({ type: "email", hints: "email" })];
    expect(classify(form(email, { own: "Join 20,000 readers Sign up", main: false })).kind).not.toBe("signup");
    expect(classify(form(email, { own: "Newsletter Subscribe" })).kind).toBeNull();
    expect(classify(form(email, { own: "Sign up Continue", page: "Log in to Orbit" })).kind).not.toBe("signup");
    expect(classify(form(email, { own: "Get updates Join", aside: true })).kind).toBeNull();
  });
});
