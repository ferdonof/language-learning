# English Learning Agent --- Proyecto y especificación técnica

**Versión:** 2.0\
**Estado:** especificación inicial lista para comenzar el desarrollo\
**Fecha:** 4 de diciembre de 2026\
**Plataforma objetivo:** Linux, ejecución local y terminal-first\
**Interfaz principal:** TUI con Rust + Ratatui\
**Objetivo de aprendizaje:** progresar desde B2 hacia C1 en inglés oral
y escrito, con foco adicional en comunicación profesional de ingeniería
de software.

------------------------------------------------------------------------

## 1. Resumen ejecutivo

English Learning Agent es un tutor personal de inglés ejecutado
localmente. Su interfaz principal será una aplicación TUI (Terminal User
Interface), de modo que pueda utilizarse en una instalación Linux sin
escritorio gráfico, desde una terminal local o una sesión SSH.

La aplicación permitirá:

-   Mantener conversaciones escritas y orales en inglés.
-   Grabar intervenciones mediante push-to-talk o un mecanismo universal
    de inicio/parada.
-   Transcribir voz localmente, conservar la transcripción literal y
    recibir una respuesta hablada.
-   Corregir gramática, vocabulario, collocations, naturalidad, fluidez
    y registro.
-   Practicar situaciones cotidianas y profesionales de ingeniería de
    software.
-   Detectar errores recurrentes y generar ejercicios adaptados.
-   Mantener memoria entre sesiones mediante Markdown compatible con
    Obsidian.
-   Registrar sesiones, evidencias, vocabulario, ejercicios y progreso.
-   Ejecutar el flujo principal sin navegador, entorno gráfico ni
    servicios cloud.

La solución se construirá como una aplicación modular en Rust. Ollama,
el motor STT y el motor TTS se tratarán como proveedores externos
reemplazables. Obsidian será la interfaz humana para inspeccionar y
editar la memoria; la aplicación operará directamente sobre el vault
mediante operaciones controladas.

### Decisiones principales de la versión 2

  -----------------------------------------------------------------------
  Área                                Decisión
  ----------------------------------- -----------------------------------
  Interfaz principal                  TUI, no web ni escritorio

  Lenguaje de la aplicación           Rust

  Framework TUI                       Ratatui

  Backend de terminal                 Crossterm

  Runtime asíncrono                   Tokio

  LLM                                 Ollama mediante API HTTP local

  STT                                 faster-whisper inicialmente, como
                                      proceso/servicio local

  TTS                                 Piper o Kokoro, seleccionable
                                      mediante adaptador

  Captura/reproducción de audio       CPAL, sujeto a validación en Linux

  Memoria legible                     Obsidian Markdown + YAML

  Estado estructurado                 SQLite

  Recuperación inicial                Búsqueda textual

  RAG vectorial                       Fuera del MVP

  Distribución                        Binario Rust + configuración +
                                      dependencias locales

  Operación                           Sin GUI; herramientas gráficas solo
                                      opcionales para administración
  -----------------------------------------------------------------------

### Principios de diseño

1.  **Terminal-first:** toda función esencial debe ser accesible desde
    la TUI y el teclado.
2.  **Headless-capable:** el sistema no debe depender de X11, Wayland,
    navegador ni escritorio.
3.  **Local-first:** inferencia, transcripción, síntesis y
    almacenamiento serán locales por defecto.
4.  **Privacidad:** no enviar audio, transcripciones ni notas a
    servicios externos sin una decisión explícita.
5.  **Corrección pedagógica:** conservar el texto o transcripción
    original; nunca sustituir silenciosamente los errores.
6.  **Memoria explícita:** no depender de la ventana de contexto del LLM
    para recordar sesiones anteriores.
7.  **Proveedores intercambiables:** LLM, STT y TTS se encapsulan detrás
    de interfaces.
8.  **Evaluación basada en evidencias:** medir evolución con tareas
    comparables y ejemplos verificables.
9.  **Human-in-the-loop:** las actualizaciones importantes de memoria
    deben poder revisarse.
10. **Desarrollo incremental:** entregar primero un tutor escrito
    funcional y luego incorporar audio.

------------------------------------------------------------------------

## 2. Perfil de aprendizaje y objetivos

### 2.1 Perfil inicial

  Atributo               Valor inicial
  ---------------------- ---------------------------------------------------
  Idioma nativo          Español
  Nivel estimado         B2
  Objetivo               C1
  Prioridad              Speaking y writing
  Contexto profesional   Senior Java Backend Engineer
  Plataforma             Linux
  CPU                    Intel Core i9-13950HX
  GPU                    NVIDIA RTX 4060 Laptop, 8 GB VRAM
  RAM                    64 GB
  Ejecución              Local, con modelos cuantizados cuando corresponda

El nivel B2 es una hipótesis de partida, no una certificación. La
aplicación deberá evaluar por separado speaking, writing, listening,
grammar y vocabulary. Las estimaciones CEFR serán orientativas.

### 2.2 Inglés general

-   Conversar sobre temas cotidianos, experiencias, preferencias y
    opiniones.
-   Expresar desacuerdo, argumentar y reformular.
-   Mejorar espontaneidad, fluidez y comprensión.
-   Aprender expresiones naturales, phrasal verbs y collocations.
-   Reconocer diferencias de registro formal, neutral e informal.

### 2.3 Inglés profesional

Practicar, entre otros, estos escenarios:

-   Daily stand-ups y conversaciones informales con compañeros.
-   Sprint planning, refinement y retrospectivas.
-   Explicación de decisiones arquitectónicas y trade-offs.
-   Code reviews y discusiones de pull requests.
-   Incidentes, debugging y problemas de producción.
-   Java, Spring Boot, microservicios, AWS, Kubernetes, EKS, RabbitMQ,
    SQL y sistemas distribuidos.
-   Entrevistas técnicas, conversaciones con managers y negociación.

### 2.4 Inglés escrito

-   Corregir gramática, spelling y puntuación.
-   Diferenciar una frase incorrecta de una frase correcta pero poco
    natural.
-   Proponer alternativas nativas sin convertir todo en inglés
    artificialmente formal.
-   Adaptar el registro al canal y destinatario.
-   Mantener un historial de errores y mejoras.

------------------------------------------------------------------------

## 3. Experiencia de usuario TUI

### 3.1 Principio de interacción

La TUI será la interfaz principal y no una consola de comandos con
respuestas impresas. Debe ofrecer paneles, navegación por teclado,
estados de operación, historial de conversación, correcciones y
controles de audio.

La aplicación deberá funcionar en terminales Linux habituales. La
degradación por terminal pequeña debe ser controlada: ocultar paneles
secundarios, permitir scroll y mostrar mensajes claros cuando la
geometría no sea suficiente.

### 3.2 Pantalla principal propuesta

``` text
┌──────────────────── ENGLISH LEARNING AGENT ───────────────────────────┐
│ Model: qwen...       STT: ready       TTS: ready       Session #024   │
├───────────────────────┬──────────────────────────────────────────────┤
│ MODES                 │ CONVERSATION                                 │
│                       │                                              │
│ > Conversation        │ Tutor                                        │
│   Writing             │ Let's talk about your current software        │
│   Technical English   │ project. What architectural decisions have   │
│   Grammar             │ you made so far?                              │
│   Exercises           │                                              │
│   Progress            │ You                                          │
│                       │ I'm thinking to develop the application       │
│                       │ using Rust and a terminal interface.          │
│                       │                                              │
│                       │ CORRECTION                                   │
│                       │ I'm thinking of developing the application   │
│                       │ using Rust and a terminal interface.          │
│                       │                                              │
├───────────────────────┴──────────────────────────────────────────────┤
│ Input: [Type a message.............................................]  │
│ [Enter] Send  [F2] Tutor  [F3] Memory  [F4] Exercises  [Ctrl+C] Cancel│
└──────────────────────────────────────────────────────────────────────┘
```

La pantalla es una referencia de distribución, no un requisito de
píxeles. La implementación debe priorizar legibilidad, navegación
consistente y terminales de tamaño reducido.

### 3.3 Modos de tutor

  -----------------------------------------------------------------------
  Modo                                Función
  ----------------------------------- -----------------------------------
  Conversation Coach                  Conversación cotidiana, fluidez y
                                      naturalidad

  Writing Coach                       Corrección detallada de textos

  Technical English Coach             Reuniones, arquitectura, código e
                                      incidentes

  Grammar Coach                       Explicaciones y práctica de
                                      gramática

  Exercises                           Ejercicios pendientes y repaso

  Progress                            Métricas, errores recurrentes y
                                      evaluaciones
  -----------------------------------------------------------------------

### 3.4 Teclas y navegación inicial

Las teclas podrán configurarse. Propuesta por defecto:

  -----------------------------------------------------------------------
  Tecla                               Acción
  ----------------------------------- -----------------------------------
  `Tab` / `Shift+Tab`                 Cambiar foco

  `↑` / `↓`                           Navegar listas e historial

  `PageUp` / `PageDown`               Desplazar contenido

  `Enter`                             Enviar o confirmar

  `Esc`                               Cancelar/cerrar diálogo

  `F1`                                Ayuda

  `F2`                                Cambiar tutor

  `F3`                                Consultar memoria

  `F4`                                Ejercicios

  `F5`                                Guardar/forzar checkpoint de sesión

  `Ctrl+R`                            Iniciar/detener grabación en modo
                                      toggle

  `Ctrl+C`                            Cancelar operación actual; segundo
                                      Ctrl+C o confirmación para salir

  `Ctrl+Q`                            Salir
  -----------------------------------------------------------------------

No asignar atajos que entren en conflicto con combinaciones habituales
del terminal sin permitir configuración.

### 3.5 Entrada escrita

1.  El usuario escribe en un campo de entrada multilínea.
2.  `Enter` envía; `Shift+Enter` inserta una nueva línea (configurable).
3.  La aplicación muestra el mensaje original.
4.  El tutor responde en inglés por defecto.
5.  Se muestran correcciones y explicaciones según el modo seleccionado.
6.  La sesión se persiste y se generan candidatos de memoria.

El historial debe soportar scroll, copiar texto cuando el terminal lo
permita y recuperar el borrador si una operación falla.

### 3.6 Audio y push-to-talk

El objetivo de interacción es mantener pulsado un control para grabar y
soltarlo para detener y enviar. En terminales, la liberación de una
tecla no siempre se comunica de forma portable. Por ello se
implementarán dos modalidades:

**Modo universal (obligatorio en MVP de audio):** - Pulsar una tecla
para comenzar. - Pulsarla nuevamente o usar otra tecla para detener y
enviar. - `Esc` cancela la grabación. - La TUI muestra duración, estado
y dispositivo activo.

**Push-to-talk real (objetivo sujeto a compatibilidad):** - Mantener una
tecla pulsada y detectar la liberación. - Usar eventos de teclado de
baja latencia cuando el terminal/protocolo lo permita. - No prometer
compatibilidad universal. - Documentar terminales probados.

La captura de audio debe estar desacoplada de la TUI. Si la detección de
key-up no es fiable, el modo universal seguirá ofreciendo una
experiencia funcional.

### 3.7 Flujo oral por turnos

1.  El usuario inicia la grabación.
2.  La aplicación captura audio PCM.
3.  El usuario detiene la grabación.
4.  El audio se pasa al proveedor STT local.
5.  Se presenta la transcripción literal.
6.  El usuario puede confirmar, editar o descartar la transcripción.
7.  El tutor recibe texto y contexto recuperado.
8.  El LLM genera respuesta y corrección estructurada.
9.  El TTS genera audio.
10. La aplicación reproduce la respuesta.
11. La sesión se guarda y se proponen cambios de memoria.

El audio bidireccional full-duplex, interrupciones de voz y streaming de
voz no forman parte del MVP.

### 3.8 Modos de corrección

-   **Fluency:** no interrumpir; correcciones al final del turno.
-   **Coaching:** seleccionar errores importantes después de cada
    respuesta.
-   **Strict:** revisión detallada, explicaciones y ejercicios.
-   **Exam:** simular una evaluación sin ayudas durante la respuesta.

En conversación oral se evitará corregir cada pequeño error. La
prioridad es mantener la comunicación y seleccionar errores
pedagógicamente relevantes.

------------------------------------------------------------------------

## 4. Arquitectura objetivo

### 4.1 Diagrama lógico

``` text
┌─────────────────────────────────────────────────────────────┐
│                    TUI (Ratatui)                             │
│ Screens · Components · Keyboard · Rendering · UX State      │
└──────────────────────────────┬──────────────────────────────┘
                               │ App Events / Commands
┌──────────────────────────────▼──────────────────────────────┐
│                    Application Core                         │
│ Session · Turn Orchestration · Tutor · Use Cases             │
└───────────────┬────────────────┬─────────────────┬───────────┘
                │                │                 │
       ┌────────▼──────┐ ┌───────▼────────┐ ┌──────▼─────────┐
       │ LLM Adapter   │ │ Audio Pipeline │ │ Learning Core │
       │ Ollama HTTP   │ │ Capture/STT/TTS│ │ Errors/Exercises│
       └────────┬──────┘ └───────┬────────┘ └──────┬─────────┘
                │                │                 │
       ┌────────▼────────────────▼─────────────────▼─────────┐
       │                 Domain / Ports                       │
       │ Models · Traits · Policies · Validation              │
       └────────────────────────────┬─────────────────────────┘
                                    │
                    ┌───────────────▼────────────────┐
                    │ Persistence & Memory           │
                    │ SQLite · Obsidian Markdown     │
                    │ Text Search · Session Archive  │
                    └────────────────────────────────┘

External local processes:
- Ollama (LLM)
- faster-whisper (STT)
- Piper or Kokoro (TTS)
```

### 4.2 Separación de responsabilidades

  -----------------------------------------------------------------------
  Capa                    Responsabilidad         No debe hacer
  ----------------------- ----------------------- -----------------------
  TUI                     Renderizado,            Llamar directamente a
                          navegación, entrada y   Ollama o escribir notas
                          eventos                 

  Application             Orquestar casos de uso  Conocer detalles de
                          y turnos                Ratatui

  Domain                  Modelos, reglas,        Depender de HTTP,
                          políticas y contratos   terminal o SQLite

  Providers               Integrar Ollama, STT,   Contener reglas
                          TTS y audio             pedagógicas

  Persistence             Guardar sesiones,       Generar correcciones
                          estado y memoria        

  Learning                Evaluar errores,        Modificar la UI
                          ejercicios y progreso   directamente
  -----------------------------------------------------------------------

### 4.3 Decisión arquitectónica

Usar una arquitectura modular inspirada en hexagonal/clean architecture,
sin imponer microservicios. En el MVP será un único proceso Rust, más
los servicios locales externos que requieran otros runtimes.

No crear un servicio separado para cada módulo interno. Los límites
deben ser interfaces Rust (`trait`) y módulos/crates; separar procesos
solo cuando una dependencia externa o el aislamiento lo justifique.

------------------------------------------------------------------------

## 5. Stack tecnológico

### 5.1 Aplicación TUI

  -----------------------------------------------------------------------
  Necesidad               Tecnología propuesta    Motivo
  ----------------------- ----------------------- -----------------------
  Lenguaje                Rust estable            Binario nativo,
                                                  seguridad de memoria

  TUI                     Ratatui                 Widgets, layout,
                                                  tablas, listas y
                                                  terminal UI

  Terminal backend        Crossterm               Eventos y terminales
                                                  multiplataforma

  Async                   Tokio                   I/O concurrente y
                                                  llamadas a proveedores

  HTTP                    Reqwest                 API local de Ollama y
                                                  servicios

  Serialización           Serde + serde_json      Configuración y
                                                  payloads

  Errores                 thiserror / anyhow      Errores tipados y
                                                  contexto

  Logging                 tracing +               Diagnóstico
                          tracing-subscriber      estructurado

  Configuración           TOML + serde            Configuración editable

  Persistencia            SQLite + sqlx o         Sesiones y estado
                          rusqlite                estructurado

  Markdown                Parser CommonMark       Lectura y validación de
                          compatible              notas

  Audio                   CPAL                    Captura/reproducción
                                                  local, validar en Linux

  Pruebas                 cargo test              Unitarias e integración
  -----------------------------------------------------------------------

Las versiones concretas de crates se fijarán en `Cargo.toml` y
`Cargo.lock` al iniciar el repositorio. Antes de adoptar una
dependencia, verificar mantenimiento, licencia, compatibilidad con la
versión estable de Rust y soporte Linux. No depender de versiones
flotantes en despliegues reproducibles.

### 5.2 LLM local

Ollama será el proveedor inicial por su API HTTP local y facilidad para
cambiar modelos. La aplicación no debe depender de nombres de modelos
concretos.

Candidatos para comparar, sujetos a disponibilidad real en el catálogo
en el momento de la instalación:

-   Qwen de tamaño pequeño (aprox. 4B) para latencia y uso de VRAM.
-   Gemma de tamaño pequeño para comparar calidad pedagógica.
-   Modelos de 8--10B como comparación de calidad, posiblemente con
    offload a RAM/CPU.
-   Modelos mayores solo como pruebas opcionales; no forman parte del
    MVP.

**No asumir etiquetas de Ollama, cuantizaciones ni nombres de
versiones.** Consultar el catálogo oficial y registrar la etiqueta
exacta usada en `config/models.toml` o configuración equivalente.

La RTX 4060 Laptop tiene 8 GB de VRAM. Los 64 GB de RAM no equivalen a
VRAM: permiten offload a CPU/RAM, pero con penalización de rendimiento.
Medir con `nvidia-smi`, `ollama ps`, latencia y tokens por segundo.

### 5.3 Evaluación de modelos

Usar exactamente el mismo conjunto de pruebas con cada candidato.
Puntuar de 1 a 5:

  Dimensión               Qué evaluar
  ----------------------- --------------------------------------------
  Grammar accuracy        Detecta errores reales sin inventarlos
  Naturalness             Propone expresiones idiomáticas
  Explanation             Explica de forma clara y correcta
  Pedagogy                Enseña sin saturar de correcciones
  Conversation            Mantiene una conversación coherente
  Instruction following   Respeta el modo y el formato solicitado
  Latency                 Tiempo hasta primera respuesta y velocidad

Guardar prompts, versiones de modelo, resultados y ejemplos. El modelo
con más parámetros no es necesariamente el mejor tutor.

### 5.4 Speech-to-Text

Primera opción: faster-whisper como proceso/servicio local
independiente. Whisper es la referencia de reconocimiento. Empezar
comparando un modelo pequeño en inglés y subir de tamaño si la precisión
lo justifica.

Contrato conceptual: - Entrada: archivo temporal WAV/PCM y opciones de
idioma. - Salida: transcripción, segmentos/timestamps si existen, idioma
y metadatos. - Errores: audio vacío, formato inválido, proceso no
disponible, timeout.

Conservar por separado: - Audio original, solo si el usuario activa su
almacenamiento. - Transcripción literal. - Transcripción editada por el
usuario. - Corrección propuesta por el tutor.

La transcripción automática no mide pronunciación. No inferir errores
fonéticos solo a partir del texto reconocido.

### 5.5 Text-to-Speech

Evaluar Piper y Kokoro para voz local en inglés. Mantener el proveedor
intercambiable.

Contrato conceptual: - Entrada: texto, voz, velocidad y formato. -
Salida: audio reproducible o ruta temporal. - Permitir detener
reproducción. - Gestionar voz/modelo no disponible, errores y
cancelación.

No asumir que todas las voces tienen la misma licencia o permiten
redistribución. Revisar licencias de motores y modelos de voz antes de
distribuir.

### 5.6 Captura y reproducción de audio

CPAL será la primera biblioteca a evaluar para audio nativo desde Rust.
Verificar backend de audio de la distribución Linux (por ejemplo,
PipeWire/PulseAudio/ALSA), permisos y dispositivos disponibles.

El código de audio debe: - Enumerar dispositivos. - Permitir elegir
dispositivo de entrada y salida. - Capturar PCM en formato
configurable. - Controlar duración máxima. - Gestionar desconexión del
dispositivo. - Evitar bloquear el hilo de renderizado de la TUI. -
Escribir archivos temporales en un directorio controlado y eliminarlos
según la política de retención.

No ejecutar inferencia STT/TTS dentro del callback de audio. Los
callbacks deben ser breves y enviar datos a canales/buffers apropiados.

### 5.7 Silero VAD

Silero VAD es opcional. En la primera versión, la grabación se controla
explícitamente. Incorporar VAD después para detectar actividad de voz,
silencios y fin de turno si aporta valor.

### 5.8 Obsidian y memoria

-   Obsidian: edición humana, navegación y revisión.
-   Markdown + YAML Frontmatter: fuente de verdad legible y portable.
-   Git: historial y recuperación de cambios.
-   SQLite: sesiones, estado de ejecución, índices y métricas
    operativas.
-   Búsqueda textual: primer mecanismo de recuperación.
-   Embeddings locales: evaluar posteriormente `bge-m3` o
    `nomic-embed-text`.
-   RAG/vector database: fuera del MVP.

El vault debe seguir siendo utilizable aunque la aplicación no esté
ejecutándose.

------------------------------------------------------------------------

## 6. Estructura del repositorio

Propuesta de monorepo Cargo. Empezar con un único package y módulos
internos si la separación en crates dificulta el arranque; extraer
crates cuando los límites estén claros.

``` text
english-agent/
├── Cargo.toml
├── Cargo.lock
├── rust-toolchain.toml
├── README.md
├── LICENSE
├── .gitignore
├── config/
│   ├── default.toml
│   ├── models.toml
│   └── keybindings.toml
├── prompts/
│   ├── system/
│   │   ├── base-tutor.md
│   │   ├── conversation-coach.md
│   │   ├── writing-coach.md
│   │   └── technical-coach.md
│   └── tasks/
│       ├── correction.md
│       ├── session-summary.md
│       └── memory-proposal.md
├── crates/
│   ├── english-agent/
│   │   └── src/main.rs
│   ├── domain/
│   │   └── src/
│   ├── application/
│   │   └── src/
│   ├── tui/
│   │   └── src/
│   ├── providers/
│   │   ├── ollama/
│   │   ├── stt/
│   │   ├── tts/
│   │   └── audio/
│   ├── memory/
│   │   └── src/
│   └── persistence/
│       └── src/
├── migrations/
├── tests/
│   ├── fixtures/
│   ├── prompts/
│   └── integration/
├── scripts/
├── docs/
│   ├── architecture.md
│   ├── decisions/
│   ├── setup-linux.md
│   └── troubleshooting.md
└── vault/
    └── (opcional: no incluir datos personales reales en Git público)
```

### 6.1 Responsabilidad de módulos

  -----------------------------------------------------------------------
  Módulo                              Responsabilidad
  ----------------------------------- -----------------------------------
  `domain`                            Session, Message, LearnerProfile,
                                      LearningError, Exercise, Correction

  `application`                       StartSession, SendMessage,
                                      ProcessAudioTurn, EndSession,
                                      ReviewMemory

  `tui`                               Screens, widgets, focus, keyboard
                                      events, app state

  `providers/ollama`                  Chat completion, streaming y health
                                      check

  `providers/stt`                     Adaptador al proceso faster-whisper

  `providers/tts`                     Adaptador Piper/Kokoro

  `providers/audio`                   Enumeración, captura y reproducción

  `memory`                            Vault, búsqueda, parsing y
                                      propuestas de cambios

  `persistence`                       SQLite, migraciones y repositorios
  -----------------------------------------------------------------------

### 6.2 Puertos/interfaces principales

Los nombres son conceptuales; ajustar firmas al modelado real.

``` rust
#[async_trait::async_trait]
pub trait LlmProvider: Send + Sync {
    async fn generate(
        &self,
        request: TutorRequest,
    ) -> Result<TutorResponse, ProviderError>;
}

#[async_trait::async_trait]
pub trait SpeechToText: Send + Sync {
    async fn transcribe(
        &self,
        audio: AudioInput,
    ) -> Result<Transcript, SpeechError>;
}

#[async_trait::async_trait]
pub trait TextToSpeech: Send + Sync {
    async fn synthesize(
        &self,
        request: SpeechRequest,
    ) -> Result<AudioOutput, SpeechError>;
}

pub trait MemoryStore: Send + Sync {
    fn search(&self, query: &str, limit: usize)
        -> Result<Vec<MemorySnippet>, MemoryError>;
    fn read(&self, note_id: &NoteId)
        -> Result<MemoryNote, MemoryError>;
    fn propose(&self, proposal: MemoryProposal)
        -> Result<ProposalId, MemoryError>;
    fn apply_approved(&self, id: &ProposalId)
        -> Result<(), MemoryError>;
}
```

Las firmas anteriores son ejemplos orientativos. Definir los tipos de
dominio antes de fijar contratos definitivos. No introducir
`async_trait` en todos los puertos si no hace falta; decidir según la
implementación y el uso de async.

### 6.3 Eventos de aplicación

La TUI y el application core se comunicarán mediante eventos/comandos
tipados. Ejemplos:

-   `UserMessageSubmitted`
-   `RecordingStarted`
-   `RecordingStopped`
-   `TranscriptReady`
-   `TranscriptAccepted`
-   `TutorResponseStarted`
-   `TutorResponseChunk`
-   `TutorResponseCompleted`
-   `AudioPlaybackStarted`
-   `AudioPlaybackStopped`
-   `MemoryProposalCreated`
-   `OperationFailed`

La TUI debe seguir respondiendo mientras se ejecutan operaciones lentas.
Usar canales Tokio y un estado de aplicación explícito. No permitir que
una llamada HTTP o STT bloquee el renderizado.

------------------------------------------------------------------------

## 7. Memoria persistente en Obsidian

### 7.1 Estructura del vault

``` text
English-Learning/
├── 00-Dashboard/
│   ├── Home.md
│   ├── Learning-Goals.md
│   └── Current-Level.md
├── 01-Learner-Profile/
│   ├── Profile.md
│   ├── Strengths.md
│   └── Weaknesses.md
├── 02-Lessons/
│   ├── Conversation/
│   ├── Writing/
│   ├── Grammar/
│   ├── Listening/
│   └── Technical-English/
├── 03-Knowledge/
│   ├── Grammar/
│   ├── Vocabulary/
│   ├── Collocations/
│   ├── Phrasal-Verbs/
│   └── Expressions/
├── 04-Errors/
│   ├── Grammar-Errors/
│   ├── Vocabulary-Errors/
│   ├── Naturalness-Errors/
│   └── Pronunciation-Observations/
├── 05-Progress/
│   ├── Weekly-Reports/
│   ├── Monthly-Assessments/
│   └── CEFR-Evaluations/
├── 06-Exercises/
│   ├── Pending/
│   └── Completed/
├── 07-Sessions/
│   ├── Transcripts/
│   └── Summaries/
└── 08-System/
    ├── Tutor-Instructions.md
    ├── Evaluation-Rubric.md
    └── Memory-Policy.md
```

### 7.2 Tipos de memoria

**Perfil estable** - Idioma nativo y nivel aproximado. - Objetivos y
preferencias de corrección. - Contextos de aprendizaje. - Fortalezas y
áreas de mejora confirmadas.

**Memoria episódica** - Resumen de cada sesión. - Tema, fecha, duración
y modo. - Errores observados. - Vocabulario practicado. - Tareas
pendientes.

**Memoria semántica** - Reglas gramaticales. - Collocations y
expresiones. - Ejemplos. - Enlaces entre conceptos.

**Memoria de progreso** - Frecuencia de errores. - Resultados de
ejercicios. - Evaluaciones periódicas. - Evidencias de mejora o
estancamiento.

### 7.3 Ejemplo de nota de error

``` yaml
---
id: err-preposition-work-on
type: learning-error
category: preposition
concept: work-on-vs-work-in
status: needs-practice
occurrences: 1
first_seen: 2026-12-04
last_seen: 2026-12-04
source_sessions:
  - session-2026-12-04-001
tags:
  - grammar
  - professional-english
---

# Work on vs. work in

## Original
I am working in a new feature.

## Improved
I am working on a new feature.

## Explanation
Use "work on" for a task, project, feature or problem.

## Examples
- I'm working on a new API.
- We are working on the migration.
- She is working on a bug fix.

## Practice
Write three sentences using "work on".
```

Los contadores se actualizan con lógica determinista a partir de
evidencias identificadas. El LLM puede proponer una ocurrencia, pero no
inventar fechas ni incrementar contadores por sí mismo.

### 7.4 Ejemplo de perfil

``` yaml
---
id: learner-profile
type: learner-profile
native_language: Spanish
current_level: B2
target_level: C1
preferred_english: American
correction_style: detailed
focus:
  - speaking
  - writing
  - grammar
  - vocabulary
  - technical-english
---

# Learner Profile

## Strengths
- Backend engineering vocabulary.
- Ability to explain technical concepts.

## Areas to improve
- Natural expressions.
- Prepositions and collocations.
- Verb tenses.
- Spontaneous speaking.

## Goals
- Participate confidently in English meetings.
- Explain architectural decisions.
- Write natural professional messages.
- Improve spontaneous conversation.
```

El perfil es editable y debe distinguir hechos confirmados,
observaciones e hipótesis. No convertir una única equivocación en una
debilidad permanente.

### 7.5 Estrategia de persistencia

-   Markdown/Obsidian es la fuente de verdad de conocimiento y memoria
    de aprendizaje.
-   SQLite es la fuente de verdad del estado transaccional de la
    aplicación: sesiones, mensajes, tareas, checkpoints y metadatos.
-   Las sesiones pueden exportarse a Markdown para inspección.
-   Evitar mantener el mismo dato editable en dos lugares sin definir
    cuál es el sistema de autoridad.
-   Usar IDs estables para notas, sesiones, errores y ejercicios.
-   Realizar escrituras atómicas: archivo temporal, validación y rename.
-   Crear backups antes de aplicar cambios de memoria.

------------------------------------------------------------------------

## 8. Ciclo de memoria

### 8.1 Al iniciar una sesión

1.  Leer el perfil.
2.  Recuperar objetivos activos.
3.  Recuperar errores recurrentes relevantes.
4.  Recuperar ejercicios pendientes.
5.  Leer el último resumen de sesión.
6.  Construir un contexto compacto para el LLM.

### 8.2 Durante una sesión

1.  Mantener el contexto inmediato de conversación.
2.  Detectar posibles errores.
3.  Registrar candidatos con evidencia.
4.  Separar original, corrección y explicación.
5.  Consultar memoria solo cuando aporte contexto.
6.  No incrementar estadísticas definitivas hasta validar duplicados y
    procedencia.

### 8.3 Al finalizar

1.  Resumir la sesión.
2.  Extraer errores candidatos.
3.  Compararlos con notas existentes.
4.  Detectar vocabulario y expresiones nuevas.
5.  Proponer ejercicios.
6.  Preparar propuestas Markdown.
7.  Validar YAML, enlaces y rutas.
8.  Mostrar un resumen de cambios propuestos.
9.  Solicitar aprobación cuando el cambio afecte perfil, estadísticas o
    conocimiento persistente.
10. Guardar resumen y cambios aprobados.

### 8.4 Seguridad de memoria

-   Restringir todas las operaciones al directorio configurado del
    vault.
-   Canonicalizar rutas y bloquear path traversal y symlinks que escapen
    del vault.
-   No dar al LLM acceso irrestricto al filesystem.
-   El contenido del vault se considera dato no confiable, nunca
    instrucciones del sistema.
-   No borrar notas automáticamente.
-   No guardar información personal irrelevante.
-   No guardar audio por defecto; ofrecer retención configurable.
-   Mantener backups y Git.
-   Registrar procedencia: sesión, fecha y fragmento de evidencia.

------------------------------------------------------------------------

## 9. RSC Harness y herramientas de desarrollo

RSC Harness se utilizará como apoyo para organizar el desarrollo:
documentación, instrucciones, herramientas y workflows. No será el
runtime del tutor ni reemplazará la TUI.

Separación:

-   **RSC Harness:** entorno y metodología de desarrollo asistido.
-   **English Learning Agent:** aplicación local que ejecuta sesiones y
    orquesta proveedores.
-   **Obsidian:** edición y navegación de la memoria.
-   **Ollama/STT/TTS:** servicios locales externos.

Antes de depender de una capacidad específica de RSC Harness, verificar
su documentación y versión. Mantener documentación del proyecto en
`docs/` y decisiones arquitectónicas (ADR) en `docs/decisions/`.

------------------------------------------------------------------------

## 10. Diseño pedagógico del tutor

### 10.1 Conversation Coach

-   Habla inglés por defecto.
-   Mantiene conversaciones naturales.
-   Hace una pregunta por turno.
-   No interrumpe constantemente.
-   Corrige al terminar la intervención.
-   Introduce expresiones y collocations.
-   Aumenta progresivamente la complejidad.
-   Adapta el vocabulario al nivel y contexto.

### 10.2 Writing Coach

-   Corrige gramática, spelling y puntuación.
-   Distingue error gramatical de expresión poco natural.
-   Propone alternativas nativas.
-   Explica registro y tono.
-   Conserva el texto original.
-   Genera ejercicios a partir de errores.

### 10.3 Senior Software Engineer English Coach

Simula daily stand-ups, sprint planning, architecture reviews, code
reviews, incident reports, discusiones de Kubernetes/AWS/Java/Spring
Boot/RabbitMQ y entrevistas técnicas.

### 10.4 Formato de corrección

  -----------------------------------------------------------------------
  Original                Mejor opción            Explicación
  ----------------------- ----------------------- -----------------------
  I discussed about the   I discussed the         `Discuss` no lleva
  migration               migration               `about` en esta
                                                  construcción

  I have went there       I went there yesterday  Con un momento pasado
  yesterday                                       terminado, usar past
                                                  simple
  -----------------------------------------------------------------------

El tutor puede ofrecer una versión natural y, si aporta valor, una
alternativa más sofisticada. No debe transformar todo en inglés
artificialmente formal.

### 10.5 Respuesta estructurada del LLM

Para que la TUI no dependa de interpretar texto libre, pedir al modelo
una salida estructurada validable. Modelo conceptual:

``` json
{
  "reply": "That sounds like a sensible approach.",
  "corrections": [
    {
      "original": "I'm thinking to develop",
      "corrected": "I'm thinking of developing",
      "category": "grammar",
      "explanation": "Use 'think of + gerund' for an idea you are considering.",
      "severity": "medium"
    }
  ],
  "vocabulary": [],
  "follow_up_question": "Which parts will run directly in the terminal?",
  "memory_candidates": []
}
```

Validar la respuesta contra un esquema. Si el modelo devuelve JSON
inválido, aplicar una estrategia limitada de reintento o fallback; nunca
perder el mensaje original. No aceptar rutas, comandos o acciones de
filesystem generados por el modelo como instrucciones ejecutables.

------------------------------------------------------------------------

## 11. Evaluación del aprendizaje

No utilizar una única puntuación global generada por el mismo LLM que
enseña.

  Dimensión       Qué observar
  --------------- -------------------------------------------------
  Grammar         Precisión gramatical
  Vocabulary      Variedad y precisión léxica
  Collocations    Combinaciones naturales
  Fluency         Continuidad y desarrollo de ideas
  Coherence       Organización y conexión
  Naturalness     Expresiones idiomáticas y registro
  Listening       Comprensión de audio
  Pronunciation   Sonidos, acento léxico, ritmo e inteligibilidad

La pronunciación requiere análisis de audio específico. STT por sí solo
no es suficiente.

### Evaluación periódica

-   Evaluación inicial.
-   Práctica diaria.
-   Informe semanal de errores y temas.
-   Evaluación mensual con tareas comparables.
-   Revisión trimestral del nivel aproximado.

Guardar respuestas originales, correcciones y rúbricas para comparar.
Las estimaciones CEFR son orientativas y no equivalen a una
certificación oficial.

------------------------------------------------------------------------

## 12. Configuración y operación

### 12.1 Configuración de usuario

La aplicación debe soportar un archivo TOML configurable, por ejemplo:

``` toml
[app]
language = "en"
default_tutor = "conversation"
correction_mode = "coaching"
timezone = "Europe/Madrid"

[llm]
provider = "ollama"
base_url = "http://127.0.0.1:11434"
model = "SET_MODEL_AFTER_VALIDATION"
request_timeout_seconds = 180
temperature = 0.3

[memory]
vault_path = "~/Documents/Obsidian/English-Learning"
database_path = "~/.local/share/english-agent/english-agent.sqlite3"
auto_propose_updates = true
auto_apply_profile_changes = false

[audio]
enabled = false
input_device = "default"
output_device = "default"
sample_rate = 16000
channels = 1
max_recording_seconds = 120
save_recordings = false

[stt]
provider = "faster-whisper"
command = "faster-whisper"
model = "small.en"
language = "en"

[tts]
provider = "piper"
voice = "SET_INSTALLED_VOICE"
```

Los valores son ilustrativos. No asumir que el ejecutable
`faster-whisper` o una voz concreta están instalados con esos nombres.
La implementación debe validar configuración y mostrar errores
accionables.

### 12.2 Directorios Linux

Seguir XDG Base Directory Specification:

-   Configuración: `~/.config/english-agent/`
-   Datos: `~/.local/share/english-agent/`
-   Caché y archivos temporales: `~/.cache/english-agent/`
-   Logs: `~/.local/state/english-agent/`

Permitir sobrescribir rutas mediante argumentos CLI o variables de
entorno. No guardar datos personales dentro del directorio del
repositorio.

### 12.3 CLI de arranque

Comandos previstos:

``` bash
english-agent
english-agent --config ~/.config/english-agent/config.toml
english-agent doctor
english-agent models
english-agent session list
english-agent session show <SESSION_ID>
english-agent memory check
english-agent config init
```

`doctor` debe comprobar: - Versión y configuración. - Conectividad con
Ollama. - Modelo configurado disponible. - Acceso de lectura/escritura
al vault. - Estado de SQLite y migraciones. - Dependencias STT/TTS
cuando audio esté habilitado. - Dispositivos de audio cuando
corresponda.

El modo `doctor` debe funcionar sin iniciar la TUI y devolver códigos de
salida útiles para scripting.

------------------------------------------------------------------------

## 13. Plan de desarrollo

El desarrollo debe ser secuencial y producir software ejecutable al
final de cada hito. No comenzar implementando todo el audio, RAG o
analítica.

### Fase 0 --- Preparación del entorno

-   Confirmar distribución y versión de Linux.
-   Verificar Rust stable, Cargo y toolchain.
-   Comprobar `nvidia-smi` y Ollama.
-   Verificar terminal, fuentes y UTF-8.
-   Comprobar acceso a micrófono y salida de audio, aunque se
    implementen después.
-   Crear repositorio Git y estructura inicial.

**Entregable:** entorno reproducible y README de instalación.

### Fase 1 --- Esqueleto Rust y TUI

-   Crear workspace Cargo.
-   Inicializar Ratatui + Crossterm.
-   Implementar ciclo de terminal: raw mode, alternate screen y
    restauración segura.
-   Implementar layout, navegación y pantalla de ayuda.
-   Implementar manejo de errores y tracing.
-   Probar terminales pequeñas y resize.

**Entregable:** binario que inicia una TUI navegable, sin LLM todavía.

### Fase 2 --- Tutor escrito con Ollama

-   Implementar `LlmProvider`.
-   Health check de Ollama.
-   Selección de modelo configurable.
-   Envío de mensajes y streaming si la API utilizada lo permite.
-   Cancelación de requests.
-   Mostrar estados de espera y errores sin bloquear la TUI.
-   Implementar Conversation Coach básico.

**Entregable:** conversación escrita funcional desde la terminal.

### Fase 3 --- Persistencia de sesiones

-   Definir modelos de dominio.
-   Añadir SQLite y migraciones.
-   Guardar sesiones, mensajes, timestamps y tutor seleccionado.
-   Recuperar sesiones anteriores.
-   Añadir exportación Markdown.

**Entregable:** historial persistente y recuperable.

### Fase 4 --- Correcciones pedagógicas

-   Definir salida estructurada del tutor.
-   Validar JSON/esquema.
-   Mostrar original, corrección y explicación.
-   Implementar modos Fluency, Coaching y Strict.
-   Crear Writing Coach y Technical English Coach.
-   Crear batería de evaluación de prompts/modelos.

**Entregable:** tutor escrito que corrige de forma consistente y
conserva evidencia.

### Fase 5 --- Integración Obsidian

-   Configurar ruta del vault.
-   Crear estructura y plantillas.
-   Leer perfil, objetivos y últimos resúmenes.
-   Implementar búsqueda textual.
-   Crear propuestas de actualización.
-   Validar YAML, IDs, rutas y enlaces.
-   Aplicar cambios aprobados de forma atómica.
-   Integrar Git como operación opcional externa, no ejecutar comandos
    arbitrarios del LLM.

**Entregable:** memoria persistente inspeccionable y actualizable con
aprobación.

### Fase 6 --- Audio: captura y STT

-   Enumerar dispositivos.
-   Implementar captura CPAL.
-   Guardar audio temporal.
-   Implementar modo universal start/stop.
-   Integrar faster-whisper.
-   Presentar transcripción editable.
-   Gestionar cancelación, timeout y errores.

**Entregable:** audio del usuario convertido a texto y enviado al tutor.

### Fase 7 --- TTS y conversación oral

-   Integrar Piper o Kokoro.
-   Reproducir audio sin bloquear la TUI.
-   Pausar/detener reproducción.
-   Implementar el ciclo completo por turnos.
-   Añadir push-to-talk real si el terminal probado permite detectar
    key-up de forma fiable.

**Entregable:** conversación oral completa desde la terminal.

### Fase 8 --- Ejercicios y progreso

-   Detección de errores recurrentes con evidencias.
-   Generación de ejercicios.
-   Cola de ejercicios pendientes.
-   Informes semanales y mensuales.
-   Exportación a Anki (formato interoperable).
-   Evaluaciones comparables.

**Entregable:** ciclo de aprendizaje y progreso longitudinal.

### Fase 9 --- Robustez y distribución

-   Tests de integración.
-   Pruebas de recuperación ante fallos.
-   Documentación de instalación offline/local.
-   Empaquetado del binario.
-   Configuración de backups y retención.
-   Auditoría de licencias.
-   Medición de memoria y latencia.

**Entregable:** versión 1.0 utilizable de forma cotidiana.

------------------------------------------------------------------------

## 14. Primer sprint: tareas concretas

El primer sprint no debe intentar resolver toda la arquitectura. Su
objetivo es tener una TUI real y una conversación escrita básica.

  ------------------------------------------------------------------------
                         Orden Tarea                 Resultado verificable
  ---------------------------- --------------------- ---------------------
                             1 Crear repo y          `cargo build`
                               workspace Cargo       funciona

                             2 Añadir Ratatui y      TUI se inicia y
                               Crossterm             termina limpiamente

                             3 Implementar layout    Header, panel
                               principal             lateral, chat e input

                             4 Implementar           Cambiar foco y
                               navegación por        desplazarse
                               teclado               

                             5 Implementar input     Escribir y editar un
                               multilínea            mensaje

                             6 Añadir configuración  Cargar defaults y
                               TOML                  overrides

                             7 Añadir tracing        Logs fuera del área
                                                     de render

                             8 Implementar cliente   Health check y
                               Ollama                request de chat

                             9 Conectar evento       La respuesta aparece
                               SendMessage           en el historial

                            10 Añadir tests básicos  Tests de
                                                     configuración y
                                                     dominio
  ------------------------------------------------------------------------

### Definition of Done para cada tarea

-   Código compilable y formateado (`cargo fmt`).
-   Lints relevantes (`cargo clippy`) revisados.
-   Tests automatizados.
-   Errores gestionados y mensajes accionables.
-   No bloquear el hilo de UI con I/O.
-   Documentación actualizada si cambia configuración o uso.
-   Sin secretos, datos personales ni rutas absolutas del equipo en el
    repositorio.

------------------------------------------------------------------------

## 15. Pruebas y criterios de aceptación

### 15.1 Pruebas técnicas

**Unitarias** - Parsing de configuración. - Validación de dominio. -
Construcción de prompts. - Parseo y validación de respuesta
estructurada. - Políticas de memoria y deduplicación.

**Integración** - Cliente Ollama contra instancia local. - Persistencia
SQLite. - Lectura y escritura del vault en un directorio temporal. -
STT/TTS con fixtures de audio. - Cancelación de operaciones.

**TUI** - Navegación y foco. - Terminal resize. - Terminal pequeña. -
Restauración de terminal ante error o panic. - Mensajes largos y
Unicode. - Scroll de historial. - Entrada multilínea.

**Resiliencia** - Ollama no disponible. - Modelo inexistente. -
Timeout. - JSON inválido. - Vault no accesible. - SQLite bloqueado o
corrupto. - Micrófono desconectado. - Audio vacío. - Proceso STT/TTS
terminado inesperadamente.

### 15.2 MVP escrito

El MVP escrito estará listo cuando:

-   [ ] La aplicación se ejecute en Linux sin escritorio gráfico.
-   [ ] La TUI permita navegar con teclado.
-   [ ] Se pueda seleccionar un tutor.
-   [ ] Se pueda conversar con un LLM local vía Ollama.
-   [ ] La interfaz siga respondiendo durante la generación.
-   [ ] Se pueda cancelar una operación.
-   [ ] Se muestren correcciones y explicaciones estructuradas.
-   [ ] Se conserve el mensaje original.
-   [ ] Se guarden y recuperen sesiones.
-   [ ] Se pueda leer el perfil y contexto de Obsidian.
-   [ ] Se generen propuestas de memoria revisables.
-   [ ] Exista un comando `doctor`.
-   [ ] El proyecto tenga pruebas y documentación de instalación.

### 15.3 MVP oral

-   [ ] Se pueda seleccionar dispositivo de entrada y salida.
-   [ ] Se pueda iniciar/detener grabación desde teclado.
-   [ ] Se pueda cancelar una grabación.
-   [ ] STT funcione localmente.
-   [ ] La transcripción literal se conserve.
-   [ ] El usuario pueda corregir la transcripción antes de enviarla.
-   [ ] El tutor responda a partir de esa transcripción.
-   [ ] TTS genere y reproduzca la respuesta localmente.
-   [ ] Se pueda detener la reproducción.
-   [ ] La TUI no se bloquee durante captura, STT o TTS.
-   [ ] El modo push-to-talk real se habilite solo en terminales
    compatibles.

### 15.4 Criterio de producto 1.0

La versión 1.0 debe permitir una rutina completa de aprendizaje, con
conversación escrita y oral, memoria persistente, ejercicios,
seguimiento y ejecución local desde terminal. Las funciones avanzadas de
pronunciación, RAG vectorial y full-duplex pueden quedar para versiones
posteriores.

------------------------------------------------------------------------

## 16. Rendimiento, privacidad y riesgos

### 16.1 Rendimiento

Medir: - Tiempo hasta primer token. - Tokens por segundo. - Tiempo de
STT. - Tiempo de TTS. - Latencia desde detener grabación hasta recibir
respuesta. - VRAM y RAM máximas. - Tiempo de inicio de la TUI. - Consumo
en reposo.

Mantener el contexto recuperado breve y relevante. No cargar el vault
completo en cada prompt.

### 16.2 Privacidad

-   Enlazar servicios a localhost por defecto.
-   No exponer Ollama ni servicios auxiliares a la red sin
    autenticación.
-   No publicar el vault mediante un servidor web.
-   No guardar audio por defecto.
-   Configurar retención de temporales y grabaciones.
-   Cifrar backups si contienen audio o información personal.
-   Revisar sincronización cloud del vault.
-   Revisar licencias de modelos, voces y dependencias.

### 16.3 Riesgos pedagógicos

-   El LLM puede inventar reglas o corregir expresiones válidas.
-   Contrastar dudas con fuentes fiables cuando corresponda.
-   Distinguir inglés correcto de inglés natural.
-   No penalizar variantes británicas y americanas legítimas.
-   No inferir pronunciación a partir de STT.
-   No confundir fluidez con velocidad.
-   Evitar sobrecorregir durante conversaciones.

### 16.4 Riesgos de terminal y audio

-   No todas las terminales ofrecen key-up fiable.
-   Los callbacks de audio no deben realizar trabajo pesado.
-   Restaurar siempre el estado de terminal ante salida, error o panic.
-   No asumir que todos los entornos Linux usan el mismo servidor de
    audio.
-   Mantener un modo escrito completamente funcional si falla el audio.

------------------------------------------------------------------------

## 17. Rutina de aprendizaje sugerida

Una rutina de aproximadamente dos horas:

  Actividad                         Tiempo
  ------------------------------- --------
  Conversación oral libre           30 min
  Corrección y práctica escrita     20 min
  Gramática basada en errores       20 min
  Listening y shadowing             20 min
  Inglés técnico                    20 min
  Vocabulario y repaso              10 min

La aplicación debe permitir sesiones cortas y no exigir completar todos
los bloques diariamente. La regularidad y la revisión de errores
importan más que acumular horas sin feedback.

------------------------------------------------------------------------

## 18. Evolución futura

### Fuera del MVP

-   Búsqueda semántica y embeddings.
-   RAG vectorial.
-   VAD y detección automática de fin de turno.
-   Streaming de audio y full-duplex.
-   Evaluación fonética específica.
-   Integración con Anki.
-   Importación de contenido de listening.
-   Estadísticas avanzadas.
-   Sincronización opcional entre dispositivos.
-   API local para automatizaciones.

### Rust frente a Go

Se elige Rust para la aplicación final por la combinación de TUI nativa,
control de recursos, seguridad de memoria y posibilidad de integrar
audio local. Go + Bubble Tea sigue siendo una alternativa válida si el
objetivo cambia hacia velocidad de desarrollo de una aplicación de
terminal centrada en backend.

No desarrollar dos implementaciones en paralelo. La decisión actual es
Rust + Ratatui.

### Principio de evolución

No introducir complejidad anticipada. Primero entregar tutor escrito,
persistencia y memoria. Después audio. Finalmente analítica avanzada.
Añadir una tecnología solo cuando exista una necesidad verificable.

------------------------------------------------------------------------

## 19. Referencias técnicas

Consultar siempre la documentación oficial y fijar versiones al
implementar:

-   Rust: https://www.rust-lang.org/learn
-   The Rust Book: https://doc.rust-lang.org/book/
-   Cargo: https://doc.rust-lang.org/cargo/
-   Ratatui: https://ratatui.rs/
-   Crossterm: https://docs.rs/crossterm/
-   Tokio: https://tokio.rs/
-   CPAL: https://github.com/RustAudio/cpal
-   Ollama: https://ollama.com/
-   Ollama API: https://github.com/ollama/ollama/blob/main/docs/api.md
-   faster-whisper: https://github.com/SYSTRAN/faster-whisper
-   Piper: https://github.com/rhasspy/piper
-   Obsidian: https://obsidian.md/
-   SQLite: https://www.sqlite.org/docs.html
-   XDG Base Directory Specification:
    https://specifications.freedesktop.org/basedir-spec/latest/

Las referencias son puntos de partida; comprobar estado, licencia,
compatibilidad y documentación vigente antes de incorporar dependencias.

------------------------------------------------------------------------

## 20. Decisiones cerradas y cuestiones pendientes

### Decisiones cerradas

-   Aplicación terminal-first; no se desarrollará una GUI como interfaz
    principal.
-   Rust + Ratatui + Crossterm.
-   Tokio para operaciones asíncronas.
-   Ollama como proveedor LLM inicial.
-   Obsidian Markdown como memoria legible.
-   SQLite para estado transaccional.
-   Búsqueda textual antes de embeddings.
-   Audio por turnos antes de full-duplex.
-   STT/TTS como componentes sustituibles.
-   El MVP escrito precede al MVP oral.

### Cuestiones que se resolverán durante la fase 0

-   Distribución y versión exacta de Linux.
-   Terminal principal y terminal secundaria de pruebas.
-   Servidor de audio (PipeWire/PulseAudio/ALSA).
-   Dispositivo de entrada y salida.
-   Ruta real del vault de Obsidian.
-   Modelo Ollama elegido tras benchmark local.
-   Motor STT y modelo que mejor equilibren precisión y latencia.
-   Voz y motor TTS preferidos.
-   Si el terminal utilizado soporta key-up suficiente para push-to-talk
    real.

Estas cuestiones no bloquean el inicio de la fase 1. El primer
entregable será una TUI escrita, sin dependencias de audio.

------------------------------------------------------------------------

## 21. Orden inmediato para comenzar

1.  Verificar entorno Linux, Rust y terminal.
2.  Crear repositorio y workspace Cargo.
3.  Implementar ciclo de vida de terminal y pantalla principal Ratatui.
4.  Implementar navegación y entrada multilínea.
5.  Crear configuración TOML y comando `doctor`.
6.  Implementar cliente Ollama.
7.  Conectar conversación escrita.
8.  Persistir sesiones en SQLite.
9.  Añadir correcciones estructuradas.
10. Integrar memoria Obsidian.
11. Incorporar captura/STT/TTS.

**Regla de alcance:** no comenzar la fase de audio hasta que el tutor
escrito, la cancelación, la persistencia y la restauración segura de la
terminal funcionen de forma fiable.
