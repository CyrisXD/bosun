FROM node:24-alpine
ENV NODE_ENV=production PORT=8080 DB_PATH=/data/signups.db NODE_NO_WARNINGS=1
WORKDIR /app
COPY server.mjs access.mjs turnstile.mjs export.mjs ./
COPY public ./public
RUN mkdir -p /data && chown node:node /data
USER node
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s CMD wget -qO- http://127.0.0.1:8080/healthz || exit 1
CMD ["node", "server.mjs"]
