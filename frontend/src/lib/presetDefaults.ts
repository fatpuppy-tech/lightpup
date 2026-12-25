/** What a library app needs besides its image: where it keeps data, and required variables. */
export type PresetDefaults = {
  /** `name:/path/in/container` */
  volumes?: string[]
  /** `{{secret}}` becomes a random password; `${DB_HOST}` etc. are filled in by the server. */
  env?: Record<string, string>
  database?: 'mysql' | 'mariadb' | 'postgres'
}

export const PRESET_DEFAULTS: Record<string, PresetDefaults> = {
  redis: { volumes: ['data:/data'] },
  postgres: { volumes: ['data:/var/lib/postgresql/data'], env: { POSTGRES_PASSWORD: '{{secret}}' } },
  timescaledb: {
    volumes: ['data:/var/lib/postgresql/data'],
    env: { POSTGRES_PASSWORD: '{{secret}}' },
  },
  mysql: { volumes: ['data:/var/lib/mysql'], env: { MYSQL_ROOT_PASSWORD: '{{secret}}' } },
  mariadb: { volumes: ['data:/var/lib/mysql'], env: { MARIADB_ROOT_PASSWORD: '{{secret}}' } },
  mongodb: {
    volumes: ['data:/data/db'],
    env: { MONGO_INITDB_ROOT_USERNAME: 'root', MONGO_INITDB_ROOT_PASSWORD: '{{secret}}' },
  },
  influxdb: { volumes: ['data:/var/lib/influxdb2'] },
  couchdb: {
    volumes: ['data:/opt/couchdb/data'],
    env: { COUCHDB_USER: 'admin', COUCHDB_PASSWORD: '{{secret}}' },
  },
  grafana: { volumes: ['data:/var/lib/grafana'] },
  prometheus: { volumes: ['data:/prometheus'] },
  uptimkuma: { volumes: ['data:/app/data'] },
  nextcloud: { volumes: ['data:/var/www/html'] },
  vaultwarden: { volumes: ['data:/data'] },
  gitea: { volumes: ['data:/data'] },
  n8n: { volumes: ['data:/home/node/.n8n'] },
  wordpress: {
    database: 'mariadb',
    volumes: ['data:/var/www/html'],
    env: {
      WORDPRESS_DB_HOST: '${DB_HOST}',
      WORDPRESS_DB_NAME: '${DB_NAME}',
      WORDPRESS_DB_USER: '${DB_USER}',
      WORDPRESS_DB_PASSWORD: '${DB_PASSWORD}',
    },
  },
  ghost: {
    database: 'mysql',
    volumes: ['content:/var/lib/ghost/content'],
    env: {
      database__client: 'mysql',
      database__connection__host: '${DB_HOST}',
      database__connection__database: '${DB_NAME}',
      database__connection__user: '${DB_USER}',
      database__connection__password: '${DB_PASSWORD}',
    },
  },
}

export function randomSecret(length = 24): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789'
  const values = crypto.getRandomValues(new Uint32Array(length))
  return Array.from(values, (v) => alphabet[v % alphabet.length]).join('')
}

export function presetEnv(presetId: string): Record<string, string> {
  const env = PRESET_DEFAULTS[presetId]?.env ?? {}
  return Object.fromEntries(
    Object.entries(env).map(([key, value]) => [
      key,
      value === '{{secret}}' ? randomSecret() : value,
    ])
  )
}
