/**
 * Words that give a field or form away, in English, Portuguese, Spanish,
 * French, German, Italian and Dutch. Text is normalised first: accents
 * dropped, camelCase and punctuation split into lowercase words.
 */

export function normalize(text: string): string {
  return text
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, " ")
    .trim();
}

const re = (body: string) => new RegExp(`(?:^| )(?:${body})(?: |$)`);

export const PASSWORD = re(
  "pass|passw\\w*|pwd|passwd|senha\\w*|contrasena\\w*|clave|mot de passe|mdp|passwort\\w*|kennwort\\w*|wachtwoord\\w*|parola|palavra passe|password\\w*",
);

export const USERNAME = re(
  "user\\w*|usuari\\w*|utiliza\\w*|login|log in|logon|e ?mail\\w*|mail|correo|courriel|account|conta|cuenta|identif\\w*|benutzer\\w*|nutzer\\w*|anmeldename|utente|gebruiker\\w*|signin|sign in|cpf|cnpj|nif|dni|phone|telefone|celular|telefono|movil",
);

/** Text fields that are about the person, not the account. */
export const NOT_USERNAME = re(
  "first name|last name|full name|given name|family name|middle name|surname|your name|nome|nome completo|sobrenome|apelido|apellidos?|nombre|vorname|nachname|prenom|address|endereco|direccion|adresse|city|cidade|ciudad|company|empresa|captcha|birthday|nascimento",
);

export const EMAIL = re("e ?mail\\w*|correo|courriel");

export const NEW = re(
  "new|nov[ao]|nuev[ao]|neue[sn]?|nouve(?:au|lle)|nuov[ao]|create|criar|crie|crear|choose|escolh\\w*|elij\\w*|wahlen|choisi\\w*",
);

export const CONFIRM = re(
  "confirm\\w*|repeat\\w*|repet\\w*|repit\\w*|retype|re ?enter|again|verify|wiederhol\\w*|bestatig\\w*|ripeti\\w*|novamente|de novo|otra vez|encore|herhaal\\w*",
);

export const CURRENT = re("current|old|existing|atual|actual|antig[ao]|aktuell\\w*|alte[sn]?|actuel\\w*|ancien\\w*|attuale|vecchi[ao]|huidig\\w*|oud\\w*");

export const OTP = re(
  "otp|totp|one time|onetime|2fa|mfa|two factor|2 factor|second factor|2 step|two step|verification|verify|security code|auth\\w* code|authenticator|token|passcode|codigo|code|codice|verificac\\w*|bestatigungscode|sicherheitscode|einmal\\w*|verificatie\\w*|mot de passe unique",
);

/** Codes that are not one-time codes. */
export const NOT_OTP = re(
  "zip|postal|post code|postcode|cep|coupon|promo\\w*|voucher|gift|discount|desconto|captcha|country|area|card|cvv|cvc|referral|invite|invitation|convite|ddd|cupom|cupon",
);

export const SEARCH = re("search|busca\\w*|pesquis\\w*|recherche\\w*|such\\w*|cerca|query|q|find|zoek\\w*");

export const NEWSLETTER = re(
  "newsletter\\w*|subscribe\\w*|subscription|mailing list|email updates|stay in touch|keep me updated|get updates|latest news|inscreva se na|assine|novidades|suscrib\\w*|boletin|abonn\\w*|aanmelden voor",
);

export const SIGNUP = re(
  "sign ?up|signup|register|registration|create (?:an |your |new )?account|join|criar (?:uma |sua )?conta|crie (?:sua |uma )?conta|cadastr\\w*|registr\\w*|crear (?:una |tu )?cuenta|konto erstellen|s inscrire|inscription|creer (?:un |votre )?compte|iscriviti|crea (?:un )?account|account aanmaken",
);

export const LOGIN = re(
  "log ?in|login|sign ?in|signin|entrar|acessar|iniciar sesion|ingresar|acceder|anmelden|einloggen|connexion|se connecter|accedi|inloggen",
);

export const CHANGE = re(
  "(?:change|update|reset|alterar|mudar|trocar|redefinir|atualizar|cambiar|restablecer|actualizar|andern|zurucksetzen|changer|modifier|reinitialiser|cambia|reimposta|wijzig\\w*)(?: \\w+){0,2} (?:pass\\w*|senha|contrasena|passwort|mot de passe|wachtwoord)",
);

/** Payment cards, whose security code is not a one-time code. Phrases only: "card" alone is a common class name. */
export const CARD = re(
  "credit card|debit card|card number|cardnumber|cardnum|ccnumber|ccnum|cc number|card holder|cardholder|name on card|add (?:a |new )?card|save card|cvv|cvc|csc|expiry|expiration|expir\\w* date|cartao|cartoes|tarjeta|kreditkarte|karteninhaber|carte bancaire|carte de credit|numero de carte|validade|vencimiento",
);

export const NEXT = re("next|continue|proximo|avancar|continuar|seguinte|siguiente|weiter|suivant|continuer|avanti|volgende|doorgaan");

export const has = (pattern: RegExp, text: string) => pattern.test(text);

/** Checkboxes signup forms have. */
export const TERMS = re(
  "terms\\w*|conditions|privacy|agree\\w*|accept\\w*|termos|condicoes|privacidade|concordo|aceito|terminos|condiciones|acepto|bedingungen|datenschutz\\w*|akzeptiere\\w*|confidentialite|termini|accetto|voorwaarden|akkoord",
);

/** Links login forms have. */
export const FORGOT = re(
  "forgot\\w*|forgotten|reset (?:your )?password|trouble signing in|esqueci\\w*|esqueceu|olvid\\w*|vergessen|oublie\\w*|dimenticat\\w*|vergeten",
);

/** Checkboxes login forms have. */
export const REMEMBER = re(
  "remember me|keep me (?:signed|logged) in|stay (?:signed|logged) in|lembrar\\w*|manter (?:me )?conectado|recordar\\w*|mantener (?:la )?sesion|angemeldet bleiben|se souvenir de moi|rester connecte|ricordami|onthoud mij|ingelogd blijven",
);

/** Buttons and links that leave a form without submitting it. */
export const NOT_SUBMIT = re(
  "cancel|back|voltar|cancelar|zuruck|abbrechen|retour|annuler|annulla|indietro|terug|annuleren|close|fechar|cerrar|show|hide|mostrar|ocultar|esconder|forgot\\w*|esqueci\\w*|olvid\\w*|vergessen|oublie\\w*",
);

/** Password rules that leave symbols out. */
export const NO_SYMBOLS = re(
  "no special characters?|no symbols?|without (?:special characters?|symbols?)|letters and (?:numbers|digits) only|only letters and (?:numbers|digits)|alphanumeric(?: characters?)? only|only alphanumeric(?: characters?)?|sem caracteres especiais|apenas letras e numeros|somente letras e numeros|sin caracteres especiales|solo letras y numeros|keine sonderzeichen|sans caracteres speciaux",
);
